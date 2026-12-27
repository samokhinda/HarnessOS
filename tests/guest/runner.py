#!/usr/bin/env python3
"""Small serial-console driver for HarnessOS QEMU guests (stdlib only).

Used by the chaos and guest-soak scripts. Spawns `image/build/run-qemu.sh`,
waits for the shell prompt, sends commands and matches output.
"""

import atexit
import os
import re
import select
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time

REPO_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
ANSI = re.compile(r"\x1b\[[0-9;?]*[a-zA-Z]")
PROMPT = re.compile(r"harnessos:[^\r\n]*#")

# Guests still holding a QEMU process; killed on interpreter exit and on
# SIGTERM/SIGINT so a `timeout` wrapper cannot leave QEMU running (a stale
# guest keeps the host ports bound and starves the next run of CPU).
_LIVE: list["Guest"] = []


def _free_port():
    """Pick a free loopback port for the SSH/UI host forwarding rules."""
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def _kill_live():
    for guest in list(_LIVE):
        guest.close()
    del _LIVE[:]


def _install_signal_cleanup():
    def handler(signum, _frame):
        _kill_live()
        signal.signal(signum, signal.SIG_DFL)
        os.kill(os.getpid(), signum)

    for name in ("SIGTERM", "SIGINT", "SIGHUP"):
        sig = getattr(signal, name, None)
        if sig is not None:
            signal.signal(sig, handler)


atexit.register(_kill_live)
_install_signal_cleanup()


class GuestError(RuntimeError):
    pass


class Guest:
    def __init__(self, slot="a", env=None, boot_timeout=180):
        environment = os.environ.copy()
        environment.update(env or {})
        # CI x86 guests run under pure TCG (no KVM in the runner container):
        # a 512-token generation step alone can take 3-5 minutes. Scale every
        # command/prompt wait so gates stay meaningful instead of timing out;
        # boot_timeout is already chosen per test, keep it untouched.
        self.timeout_scale = max(1.0, float(os.environ.get("GUEST_TIMEOUT_SCALE", "1")))
        # Gates run back to back and `docker run -p` already publishes the
        # fixed 2222/8090 pair on the host, so default to free ports unless the
        # caller asked for a specific one.
        environment.setdefault("SSH_PORT", str(_free_port()))
        environment.setdefault("UI_PORT", str(_free_port()))
        environment["SLOT"] = slot
        arch = environment.get("HARNESSOS_ARCH", "x86_64")
        if arch == "arm64":
            # ARM64 runs on the host (HVF/KVM); the x86 script lives in Docker.
            script = "image/build/arm64/run-qemu-uefi.sh"
            environment.setdefault(
                "HARNESSOS_DISK",
                os.path.join(REPO_ROOT, "image", "out-arm64", "harnessos.img"),
            )
            # Never open the model layer that an interactive console may be
            # using: tests boot from a dedicated copy.
            model_src = (
                environment.get("HARNESSOS_TEST_MODEL")
                or environment.get("HARNESSOS_MODEL_IMG")
                or os.path.join(REPO_ROOT, "image", "out-arm64", "models.img")
            )
            shared = os.path.join(REPO_ROOT, "image", "out-arm64", "models.img")
            if os.path.abspath(model_src) == os.path.abspath(shared):
                model_copy = os.path.join(REPO_ROOT, "image", "out-arm64", "models-test.img")
                if not os.path.exists(model_copy) or os.path.getmtime(model_src) > os.path.getmtime(model_copy):
                    shutil.copyfile(model_src, model_copy)
                model_src = model_copy
            environment["MODEL_IMG"] = model_src
            environment.setdefault("HARNESSOS_MODEL_IMG", model_src)
            # Per-guest NVRAM: gates run back to back and a shared pflash
            # file races (stale HarnessBoot counters, foreign boot entries).
            # Rollback gates may explicitly request persistence across boots.
            persist = environment.get("HARNESSOS_NVRAM_PERSIST", "0") == "1"
            if persist:
                self_nvram = environment.get(
                    "AAVMF_VARS",
                    os.path.join(REPO_ROOT, "image", "out-arm64", "AAVMF_VARS.persist"),
                )
                self.persist_nvram = True
            else:
                self_nvram = os.path.join(
                    tempfile.gettempdir(),
                    f"harness-aavmf-{os.getpid()}-{int(time.time() * 1000)}.fd",
                )
                self.persist_nvram = False
            environment["AAVMF_VARS"] = self_nvram
            self.nvram = self_nvram
        else:
            script = "image/build/run-qemu.sh"
        self.proc = subprocess.Popen(
            [os.path.join(REPO_ROOT, script)],
            cwd=REPO_ROOT,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            env=environment,
        )
        self.boot_timeout = boot_timeout
        self.output = ""
        self.search = ""
        self._buffer = b""
        _LIVE.append(self)

    def _read(self, timeout):
        deadline = time.time() + timeout
        while time.time() < deadline:
            if self.proc.poll() is not None and not self._buffer:
                return ""
            ready, _, _ = select.select([self.proc.stdout], [], [], 0.5)
            if not ready:
                continue
            chunk = os.read(self.proc.stdout.fileno(), 8192)
            if not chunk:
                return ""
            self._buffer += chunk
            text = ANSI.sub("", self._buffer.decode(errors="replace"))
            self._buffer = b""
            self.output += text
            self.search = (self.search + text)[-16384:]
            return text
        return ""

    def wait_for(self, pattern, timeout=180):
        regex = re.compile(pattern)
        deadline = time.time() + timeout * self.timeout_scale
        while time.time() < deadline:
            text = self._read(1)
            if not text and self.search and regex.search(self.search):
                return self.search
            if text and regex.search(self.search):
                return self.search
        raise GuestError(
            f"timeout waiting for {pattern!r}; tail:\n{self.tail()}"
        )

    def wait_prompt(self, timeout=None):
        self.search = ""
        self.wait_for(PROMPT.pattern, timeout or self.boot_timeout)

    def send(self, command):
        self.proc.stdin.write((command + "\n").encode())
        self.proc.stdin.flush()

    def run(self, command, timeout=180):
        # Drop the previous prompt from the search window, then send the command.
        self.search = ""
        self.send(command)
        text = self.wait_for(PROMPT.pattern, timeout=timeout)
        # The search window contains the command echo, its output and the prompt.
        return text

    def run_shell(self, script, timeout=1800):
        """Run a shell snippet and return everything until the next prompt."""
        return self.run(script, timeout=timeout)

    def kill(self):
        """Simulate power loss (SIGKILL to QEMU, no guest shutdown)."""
        try:
            self.proc.send_signal(signal.SIGKILL)
        except ProcessLookupError:
            pass
        try:
            self.proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.proc.kill()

    def poweroff(self, timeout=90):
        self.send("poweroff -f")
        try:
            self.proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            self.kill()
            raise GuestError("guest did not power off")

    def tail(self, limit=4000):
        return self.output[-limit:]

    def close(self):
        nvram = getattr(self, "nvram", None)
        if nvram and not getattr(self, "persist_nvram", False):
            try:
                os.remove(nvram)
            except FileNotFoundError:
                pass
        if self in _LIVE:
            _LIVE.remove(self)
        if self.proc.poll() is None:
            self.kill()
        try:
            self.proc.stdin.close()
        except Exception:
            pass


def require(predicate, message, guest=None):
    if predicate:
        return
    detail = f"\n--- guest tail ---\n{guest.tail()}" if guest is not None else ""
    raise GuestError(message + detail)


def main():
    """Sanity check: boot and print the prompt."""
    guest = Guest(slot=os.environ.get("SLOT", "a"))
    try:
        guest.wait_prompt()
        print("guest: prompt OK")
        print(guest.run("harnessctl health"))
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except GuestError as error:
        print(f"guest: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
