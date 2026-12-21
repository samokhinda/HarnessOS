//! Minimal Landlock filesystem confinement for an agent runtime.
//!
//! The runtime gets read/execute on system binaries and config, read/write on
//! `/work`, its own state, `/tmp`, and the per-agent socket directory. All
//! other filesystem writes (and reads outside these roots) are denied after
//! `restrict_self`.

use std::ffi::CString;
use std::path::Path;

const SYS_CREATE_RULESET: libc::c_long = 444;
const SYS_ADD_RULE: libc::c_long = 445;
const SYS_RESTRICT_SELF: libc::c_long = 446;

const CREATE_RULESET_VERSION: u32 = 1;
const RULE_PATH_BENEATH: u32 = 1;

const EXECUTE: u64 = 1 << 0;
const WRITE_FILE: u64 = 1 << 1;
const READ_FILE: u64 = 1 << 2;
const READ_DIR: u64 = 1 << 3;
const REMOVE_DIR: u64 = 1 << 4;
const REMOVE_FILE: u64 = 1 << 5;
const MAKE_DIR: u64 = 1 << 7;
const MAKE_REG: u64 = 1 << 8;
const MAKE_SOCK: u64 = 1 << 9;
const MAKE_FIFO: u64 = 1 << 10;
const MAKE_SYM: u64 = 1 << 12;
const TRUNCATE: u64 = 1 << 14;

const READ: u64 = READ_FILE | READ_DIR;
const WRITE: u64 = WRITE_FILE
    | REMOVE_DIR
    | REMOVE_FILE
    | MAKE_DIR
    | MAKE_REG
    | MAKE_SOCK
    | MAKE_FIFO
    | MAKE_SYM
    | TRUNCATE;

/// Rights that are valid on a non-directory inode. `landlock_add_rule` returns
/// `EINVAL` when a directory-only right (e.g. `READ_DIR`) is attached to a
/// regular file, which used to abort the whole ruleset and silently disable
/// confinement for the agent.
const FILE_ACCESS: u64 = EXECUTE | WRITE_FILE | READ_FILE | TRUNCATE;

/// Rights that are valid on a directory inode.
const DIR_ACCESS: u64 = EXECUTE
    | WRITE_FILE
    | READ_FILE
    | READ_DIR
    | REMOVE_DIR
    | REMOVE_FILE
    | MAKE_DIR
    | MAKE_REG
    | MAKE_SOCK
    | MAKE_FIFO
    | MAKE_SYM
    | TRUNCATE;

#[derive(Clone, Copy, Debug)]
enum Kind {
    Dir,
    File,
}

/// Mask `access` down to the rights the kernel accepts for `kind`.
fn rule_access(kind: Kind, access: u64) -> u64 {
    match kind {
        Kind::Dir => access & DIR_ACCESS,
        Kind::File => access & FILE_ACCESS,
    }
}

#[repr(C)]
struct RulesetAttr {
    handled_access_fs: u64,
}

#[repr(C)]
struct PathBeneathAttr {
    allowed_access: u64,
    parent_fd: i32,
}

pub fn apply(state_dir: &Path) -> Result<(), String> {
    let handled = EXECUTE | READ | WRITE;
    let attr = RulesetAttr {
        handled_access_fs: handled,
    };
    // SAFETY: the kernel reads a fixed-size attr; no pointers are retained.
    let ruleset_fd = unsafe {
        libc::syscall(
            SYS_CREATE_RULESET,
            &attr as *const RulesetAttr,
            std::mem::size_of::<RulesetAttr>(),
            0,
        )
    };
    if ruleset_fd < 0 {
        return Err(format!(
            "landlock_create_ruleset: {}",
            std::io::Error::last_os_error()
        ));
    }
    let ruleset_fd = ruleset_fd as i32;
    let result = (|| -> Result<(), String> {
        let state_dir = state_dir
            .to_str()
            .ok_or_else(|| "state dir is not UTF-8".to_string())?;
        for (path, kind, access) in [
            ("/usr", Kind::Dir, READ | EXECUTE),
            ("/lib", Kind::Dir, READ | EXECUTE),
            ("/lib64", Kind::Dir, READ | EXECUTE),
            ("/bin", Kind::Dir, READ | EXECUTE),
            ("/sbin", Kind::Dir, READ | EXECUTE),
            ("/etc/harness.toml", Kind::File, READ),
            // The agent reports the profile it is actually served by; without
            // this rule it silently falls back to the manifest model name.
            ("/etc/llmgw.json", Kind::File, READ),
            // `llm-active` names the OS-wide profile; it sits above the
            // per-agent state dir, which is the only writable part.
            ("/var/lib/harness/llm-active", Kind::File, READ),
            ("/etc/passwd", Kind::File, READ),
            ("/etc/group", Kind::File, READ),
            ("/etc/nsswitch.conf", Kind::File, READ),
            ("/etc/hosts", Kind::File, READ),
            ("/etc/resolv.conf", Kind::File, READ),
            ("/etc/ssl", Kind::Dir, READ | EXECUTE),
            ("/proc", Kind::Dir, READ),
            ("/dev", Kind::Dir, READ | WRITE),
            ("/tmp", Kind::Dir, READ | WRITE),
            ("/work", Kind::Dir, READ | WRITE | EXECUTE),
            ("/run/harness", Kind::Dir, READ | WRITE | EXECUTE),
            (state_dir, Kind::Dir, READ | WRITE),
        ] {
            allow(&ruleset_fd, path, rule_access(kind, access))?;
        }
        // SAFETY: prctl/syscall arguments are integers.
        let rc = unsafe {
            libc::syscall(
                SYS_RESTRICT_SELF,
                ruleset_fd,
                0,
                std::mem::size_of::<RulesetAttr>(),
            )
        };
        if rc != 0 {
            return Err(format!(
                "landlock_restrict_self: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    })();
    // SAFETY: close the just-created fd.
    unsafe {
        libc::close(ruleset_fd);
    }
    result
}

fn allow(ruleset_fd: &i32, path: &str, access: u64) -> Result<(), String> {
    let c_path = CString::new(path).map_err(|_| format!("path contains NUL: {path}"))?;
    // SAFETY: open a path for Landlock; O_PATH does not read file contents.
    let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
    if fd < 0 {
        // Optional roots may not exist (e.g. /lib64); skip them.
        return Ok(());
    }
    let attr = PathBeneathAttr {
        allowed_access: access,
        parent_fd: fd,
    };
    // SAFETY: kernel reads a fixed-size attr referencing a live fd.
    let rc = unsafe {
        libc::syscall(
            SYS_ADD_RULE,
            *ruleset_fd,
            RULE_PATH_BENEATH,
            &attr as *const PathBeneathAttr,
            0,
        )
    };
    // SAFETY: close path fd.
    unsafe {
        libc::close(fd);
    }
    if rc != 0 {
        return Err(format!(
            "landlock_add_rule {path}: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

#[allow(dead_code)]
const _VERSION_PROBE: u32 = CREATE_RULESET_VERSION;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_rules_drop_directory_only_rights() {
        let access = rule_access(Kind::File, READ | EXECUTE);
        assert_eq!(access, READ_FILE | EXECUTE);
        assert_eq!(
            access & (READ_DIR | MAKE_DIR | REMOVE_DIR | REMOVE_FILE | MAKE_SOCK),
            0
        );
    }

    #[test]
    fn file_rules_keep_truncate() {
        assert_eq!(rule_access(Kind::File, WRITE), WRITE_FILE | TRUNCATE);
    }

    #[test]
    fn dir_rules_keep_directory_rights() {
        assert_eq!(rule_access(Kind::Dir, READ | WRITE), READ | WRITE);
        assert_ne!(rule_access(Kind::Dir, READ) & READ_DIR, 0);
    }
}
