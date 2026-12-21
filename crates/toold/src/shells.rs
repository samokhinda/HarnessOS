//! Persistent PTY-backed shell for the native bash executor.
//!
//! One shell per owner Session. The shell runs attached to a real PTY, so
//! terminal programs, job control and Ctrl-C behave like an interactive
//! terminal. The sandbox (uid/landlock/seccomp/cgroup) is applied by
//! `toold __sandbox_exec` before exec'ing bash.

use crate::sandbox;
use std::collections::HashMap;
use std::ffi::CStr;
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::io::{AsRawFd, FromRawFd};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const SEND_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_COLS: u16 = 80;
const DEFAULT_ROWS: u16 = 24;
const TIOCSWINSZ: libc::c_ulong = 0x5414;

struct Shell {
    child: Child,
    master: File,
    rx: Receiver<Vec<u8>>,
    buffer: Vec<u8>,
    token: String,
}

static SHELLS: OnceLock<Mutex<HashMap<String, Shell>>> = OnceLock::new();
/// Master fd/pid copies for signal/resize. Kept separate from SHELLS so
/// Ctrl-C is not blocked while a send() is waiting for the command to finish.
static SIGNALS: OnceLock<Mutex<HashMap<String, (i32, i32)>>> = OnceLock::new();

fn shells() -> &'static Mutex<HashMap<String, Shell>> {
    SHELLS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn signals() -> &'static Mutex<HashMap<String, (i32, i32)>> {
    SIGNALS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn shell_command(token: &str) -> Command {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("toold"));
    let uid = sandbox::uid_for("workspace:/work");
    let mut command = Command::new(exe);
    command
        .arg("__sandbox_exec")
        .env("TOOLD_CHILD_SHELL", "1")
        .env("TOOLD_CHILD_SHELL_INTERACTIVE", "1")
        .env("TOOLD_CHILD_PTY", "1")
        .env("TOOLD_CHILD_DIR", "/bin")
        .env(
            "TOOLD_CHILD_EXEC",
            "/bin:/usr/bin:/usr/lib:/usr/lib/git-core:/lib:/lib64",
        )
        .env(
            "TOOLD_CHILD_READ",
            "/bin:/usr/bin:/usr/share:/usr/lib:/usr/lib/git-core:/lib:/lib64:/work:/tmp:/dev",
        )
        .env("TOOLD_CHILD_WRITE", "/work:/tmp:/dev")
        .env("TOOLD_CHILD_NET", "0")
        .env("TOOLD_CHILD_UID", uid.to_string())
        .env("TOOLD_CHILD_FSIZE_MB", "16")
        .env("TOOLD_CHILD_MEM_MB", "256")
        .env("TOOLD_CHILD_CPU_MS", "10000")
        .env("TERM", "linux")
        .env("HARNESS_SHELL_TOKEN", token)
        .current_dir("/work");
    command
}

fn pty_pair() -> Result<(File, File), String> {
    // SAFETY: standard PTY API; every fd is owned by a File below.
    unsafe {
        let master_fd = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC);
        if master_fd < 0 {
            return Err(format!("posix_openpt: {}", std::io::Error::last_os_error()));
        }
        if libc::grantpt(master_fd) != 0 || libc::unlockpt(master_fd) != 0 {
            libc::close(master_fd);
            return Err(format!(
                "grantpt/unlockpt: {}",
                std::io::Error::last_os_error()
            ));
        }
        let name = libc::ptsname(master_fd);
        if name.is_null() {
            libc::close(master_fd);
            return Err("ptsname returned NULL".to_string());
        }
        let path = CStr::from_ptr(name).to_string_lossy().into_owned();
        let c_path = std::ffi::CString::new(path.clone())
            .map_err(|err| format!("invalid pty path: {err}"))?;
        let slave_fd = libc::open(c_path.as_ptr(), libc::O_RDWR | libc::O_NOCTTY);
        if slave_fd < 0 {
            libc::close(master_fd);
            return Err(format!("open {path}: {}", std::io::Error::last_os_error()));
        }
        let winsize = libc::winsize {
            ws_row: DEFAULT_ROWS,
            ws_col: DEFAULT_COLS,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        if libc::ioctl(master_fd, TIOCSWINSZ, &winsize) != 0 {
            libc::close(master_fd);
            libc::close(slave_fd);
            return Err(format!("TIOCSWINSZ: {}", std::io::Error::last_os_error()));
        }
        Ok((File::from_raw_fd(master_fd), File::from_raw_fd(slave_fd)))
    }
}

fn spawn_reader(mut stream: File, sender: mpsc::Sender<Vec<u8>>) {
    std::thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        loop {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if sender.send(buffer[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
}

fn register_signal(owner: &str, master: &File, child: &Child) -> Result<(), String> {
    // Keep a duplicate master fd for signal/resize; the original is owned by
    // Shell and is closed on close/timeout.
    let fd = unsafe { libc::dup(master.as_raw_fd()) };
    if fd < 0 {
        return Err(format!(
            "dup master fd: {}",
            std::io::Error::last_os_error()
        ));
    }
    signals()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(owner.to_string(), (fd, child.id() as i32));
    Ok(())
}

fn unregister_signal(owner: &str) {
    if let Some((fd, _)) = signals()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(owner)
    {
        unsafe {
            libc::close(fd);
        }
    }
}

fn open(owner: &str) -> Result<(), String> {
    let (master, slave) = pty_pair()?;
    let slave_fd = slave.as_raw_fd();
    let token = format!(
        "__HARNESS_PTY_{}_{}__",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    );
    let child = shell_command(&token)
        .stdin(Stdio::from(
            slave.try_clone().map_err(|err| err.to_string())?,
        ))
        .stdout(Stdio::from(
            slave.try_clone().map_err(|err| err.to_string())?,
        ))
        .stderr(Stdio::from(
            slave.try_clone().map_err(|err| err.to_string())?,
        ))
        .spawn()
        .map_err(|err| format!("spawn persistent pty shell: {err}"))?;
    let reader = master
        .try_clone()
        .map_err(|err| format!("clone pty master: {err}"))?;
    let (sender, rx) = mpsc::channel::<Vec<u8>>();
    spawn_reader(reader, sender);
    register_signal(owner, &master, &child)?;
    shells()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(
            owner.to_string(),
            Shell {
                child,
                master,
                rx,
                buffer: Vec::new(),
                token,
            },
        );
    // Interactive bash prints a prompt, then readline switches the terminal to
    // raw mode and may flush queued input. Wait for the prompt *and* for
    // readline's raw mode before the first command; otherwise it is discarded.
    wait_ready(owner)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let mut termios: libc::termios = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::tcgetattr(slave_fd, &mut termios) };
        if rc == 0 && (termios.c_lflag & libc::ICANON) == 0 {
            break;
        }
        if Instant::now() >= deadline {
            return Err("persistent shell terminal did not enter raw mode".to_string());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

fn wait_ready(owner: &str) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        {
            let mut map = shells()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let Some(shell) = map.get_mut(owner) else {
                return Err("persistent shell disappeared during startup".to_string());
            };
            drain(shell);
            let text = String::from_utf8_lossy(&shell.buffer);
            if text.contains("$ ") || text.contains("# ") || text.contains("bash-") {
                shell.buffer.clear();
                return Ok(());
            }
        }
        if Instant::now() >= deadline {
            return Err("persistent shell did not become ready".to_string());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn drain(shell: &mut Shell) {
    while let Ok(chunk) = shell.rx.try_recv() {
        shell.buffer.extend_from_slice(&chunk);
    }
}

fn find_marker(buffer: &[u8], marker: &[u8]) -> Option<(usize, usize)> {
    let start = buffer
        .windows(marker.len())
        .position(|window| window == marker)?;
    let end = buffer[start..]
        .iter()
        .position(|byte| *byte == b'\n')
        .map(|offset| start + offset)?;
    Some((start, end))
}

/// Send one command into the owner's persistent PTY shell and return its output.
pub fn send(owner: &str, command: &str) -> Result<String, String> {
    if command.trim().is_empty() {
        return Err("persistent command must not be empty".to_string());
    }
    if command.len() > 16_000 {
        return Err("persistent command is too long".to_string());
    }
    {
        let map = shells()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !map.contains_key(owner) {
            drop(map);
            open(owner)?;
        }
    }
    let mut map = shells()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let shell = map
        .get_mut(owner)
        .ok_or_else(|| "persistent shell disappeared".to_string())?;
    // The interactive shell echoes the command line, so the marker must not be
    // literal in the echoed text. The shell expands its private env token only
    // when executing printf; the echoed script contains "$HARNESS_SHELL_TOKEN".
    let marker = shell.token.clone();
    let script = format!("{command}\nprintf '\\n%s%s\\n' \"$HARNESS_SHELL_TOKEN\" \"$?\"\n");
    shell
        .master
        .write_all(script.as_bytes())
        .and_then(|_| shell.master.flush())
        .map_err(|err| format!("write persistent pty: {err}"))?;

    let deadline = Instant::now() + SEND_TIMEOUT;
    loop {
        drain(shell);
        if let Some((start, end)) = find_marker(&shell.buffer, marker.as_bytes()) {
            let output = String::from_utf8_lossy(&shell.buffer[..start])
                .trim_end_matches(['\r', '\n'])
                .to_string();
            let status = String::from_utf8_lossy(&shell.buffer[start + marker.len()..end])
                .trim()
                .to_string();
            shell.buffer.drain(..=end);
            let mut text = output;
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&format!("[exit code: {status}]"));
            return Ok(text);
        }
        if let Ok(Some(status)) = shell.child.try_wait() {
            let output = String::from_utf8_lossy(&shell.buffer)
                .trim_end_matches(['\r', '\n'])
                .to_string();
            unregister_signal(owner);
            map.remove(owner);
            return Err(format!(
                "persistent shell exited (code {:?}) before completion: {output}",
                status.code()
            ));
        }
        if Instant::now() >= deadline {
            let _ = shell.child.kill();
            let _ = shell.child.wait();
            unregister_signal(owner);
            map.remove(owner);
            return Err("persistent command timed out; shell reset".to_string());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Deliver a signal to the PTY shell. INT is written to the terminal so the
/// line discipline signals the foreground process group (Ctrl-C semantics);
/// TERM/KILL target the shell's process group.
pub fn signal(owner: &str, name: &str) -> Result<String, String> {
    let signal = match name.to_ascii_uppercase().as_str() {
        "INT" | "SIGINT" | "2" => libc::SIGINT,
        "TERM" | "SIGTERM" | "15" => libc::SIGTERM,
        "KILL" | "SIGKILL" | "9" => libc::SIGKILL,
        other => return Err(format!("unsupported signal '{other}'")),
    };
    let (fd, pid) = signals()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(owner)
        .copied()
        .ok_or_else(|| "no persistent shell".to_string())?;
    // SAFETY: fd is a duplicate owned by SIGNALS; pid was obtained from Child.
    let ok = unsafe {
        if signal == libc::SIGINT {
            libc::write(fd, b"\x03".as_ptr() as *const libc::c_void, 1) == 1
        } else {
            libc::kill(-pid, signal) == 0
        }
    };
    if !ok {
        return Err(format!(
            "signal {} failed: {}",
            name,
            std::io::Error::last_os_error()
        ));
    }
    Ok(format!("signal {name} sent"))
}

/// Resize the owner's PTY.
pub fn resize(owner: &str, cols: u16, rows: u16) -> Result<String, String> {
    if cols == 0 || rows == 0 || cols > 500 || rows > 500 {
        return Err("cols/rows must be between 1 and 500".to_string());
    }
    let (fd, _) = signals()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(owner)
        .copied()
        .ok_or_else(|| "no persistent shell".to_string())?;
    let winsize = libc::winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: fd is a live pty master fd from SIGNALS.
    let rc = unsafe { libc::ioctl(fd, TIOCSWINSZ, &winsize) };
    if rc != 0 {
        return Err(format!("TIOCSWINSZ: {}", std::io::Error::last_os_error()));
    }
    Ok(format!("shell resized to {cols}x{rows}"))
}

pub fn close(owner: &str) -> Result<String, String> {
    let mut map = shells()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(mut shell) = map.remove(owner) else {
        unregister_signal(owner);
        return Ok("no persistent shell".to_string());
    };
    let pid = shell.child.id() as i32;
    unregister_signal(owner);
    // Kill the shell's process group first; interactive bash starts children
    // in their own groups, but the shell and leftovers are still cleaned up.
    unsafe {
        libc::kill(-pid, libc::SIGHUP);
        libc::kill(-pid, libc::SIGKILL);
    }
    let _ = shell.child.kill();
    let _ = shell.child.wait();
    Ok("persistent shell closed".to_string())
}

pub fn list() -> String {
    let mut map = shells()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    map.retain(|owner, shell| match shell.child.try_wait() {
        Ok(Some(_)) => {
            unregister_signal(owner);
            false
        }
        _ => true,
    });
    if map.is_empty() {
        "no persistent shells".to_string()
    } else {
        map.keys().cloned().collect::<Vec<_>>().join("\n")
    }
}
