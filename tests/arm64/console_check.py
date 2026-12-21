#!/usr/bin/env python3
"""ARM64 G1 console check: UEFI boot, shell on ttyAMA0, harnessctl health.

Drives QEMU through a pty (HVF/KVM), waits for the root shell, runs the
acceptance commands and powers the guest off.

Run through `make arm64-console-test` on the host.
"""
import os
import pty
import re
import select
import signal
import shutil
import socket
import subprocess
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
SCRIPT = os.path.join(REPO, "image", "build", "arm64", "run-qemu-uefi.sh")
LOG = os.path.join(REPO, "image", "out-arm64", "console-check.log")
PROMPT = re.compile(r"harnessos:/#")
ANSI = re.compile(r"\x1b\[[0-9;?]*[a-zA-Z]")


class Console:
    def __init__(self):
        self.master, slave = pty.openpty()
        self.proc = subprocess.Popen(
            [SCRIPT],
            cwd=REPO,
            stdin=slave,
            stdout=slave,
            stderr=slave,
            close_fds=True,
            start_new_session=True,
        )
        os.close(slave)
        self.buf = ""

    def read_until(self, predicate, timeout):
        deadline = time.time() + timeout
        while time.time() < deadline:
            ready, _, _ = select.select([self.master], [], [], 0.5)
            if not ready:
                continue
            try:
                chunk = os.read(self.master, 8192)
            except OSError:
                return None
            if not chunk:
                return None
            text = chunk.decode(errors="replace")
            self.buf += text
            if predicate(text):
                return self.buf
        return None

    def run(self, command, timeout=180):
        self.buf = ""
        os.write(self.master, (command + "\n").encode())
        return self.read_until(lambda _: PROMPT.search(self.buf), timeout)

    def close(self):
        if self.proc.poll() is None:
            self.proc.kill()
        try:
            os.close(self.master)
        except OSError:
            pass


def main():
    # Fresh NVRAM: a leftover HarnessBoot attempt counter must not flip slots.
    # Work on copies: a running interactive console holds the canonical disk,
    # model layer and UI port.
    run_dir = os.path.join(REPO, "image", "out-arm64", "run")
    os.makedirs(run_dir, exist_ok=True)
    disk = os.path.join(run_dir, "console-disk.img")
    model = os.path.join(run_dir, "console-model.img")
    shutil.copyfile(os.path.join(REPO, "image", "out-arm64", "harnessos.img"), disk)
    shutil.copyfile(os.path.join(REPO, "image", "out-arm64", "models.img"), model)
    os.environ["HARNESSOS_DISK"] = disk
    os.environ["MODEL_IMG"] = model
    def free_port():
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as probe:
            probe.bind(("127.0.0.1", 0))
            return str(probe.getsockname()[1])

    os.environ["SSH_PORT"] = free_port()
    os.environ["UI_PORT"] = free_port()
    # TCG boots much slower than HVF/KVM; allow env overrides for CI.
    boot_timeout = int(os.environ.get("CONSOLE_BOOT_TIMEOUT", "240"))
    health_budget = int(os.environ.get("CONSOLE_HEALTH_TIMEOUT", "180"))
    vars_file = os.path.join(run_dir, "console-vars.fd")
    try:
        os.remove(vars_file)
    except FileNotFoundError:
        pass
    os.environ["AAVMF_VARS"] = vars_file
    vars_path = os.path.join(REPO, "image", "out-arm64", "AAVMF_VARS.fd")
    try:
        os.remove(vars_path)
    except FileNotFoundError:
        pass
    console = Console()
    transcript = []
    ok = True
    try:
        boot = console.read_until(lambda _: PROMPT.search(console.buf), boot_timeout)
        if not boot:
            transcript.append("no shell prompt")
            transcript.append(console.buf[-3000:])
            ok = False
        else:
            # llama-server loads the model asynchronously: poll health first.
            deadline = time.time() + health_budget
            health = ""
            while time.time() < deadline:
                health = console.run("harnessctl health", 120) or ""
                if "overall: ok" in health:
                    break
                time.sleep(2)
            transcript.append(health)
            if "overall: ok" not in health:
                transcript.append("FAIL: health did not become ok")
                ok = False
            for command, needle in ([] if not ok else [
                ("uname -m", "aarch64"),
                ("harnessctl model list", "active profile: local"),
                ("harnessctl status", "qwen3-0.6b-local"),
            ]):
                out = console.run(command, 180)
                transcript.append(out or f"<no output: {command}>")
                if not out or needle not in out:
                    transcript.append(f"FAIL: {command} -> expected {needle!r}")
                    ok = False
                    break
            console.run("poweroff -f", 60)
    finally:
        console.close()

    text = ANSI.sub("", "\n".join(transcript))
    with open(LOG, "w", encoding="utf-8") as handle:
        handle.write(text)
    print(text[-4000:])
    if not ok:
        print(f"arm64 console check FAIL: {LOG}", file=sys.stderr)
        return 1
    print(f"arm64 console check PASS: {LOG}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
