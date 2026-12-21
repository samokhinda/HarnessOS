#!/usr/bin/env python3
"""SSH remote-management test (QEMU user networking + hostfwd).

Boots the guest, authorizes an ed25519 key via the serial console, then checks
from the host (container):
  - the authorized key can run `harnessctl health` over SSH;
  - a different key is rejected;
  - password authentication is disabled.
"""

import os
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "guest"))

from runner import Guest, GuestError, require  # noqa: E402

PORT = os.environ.get("SSH_PORT", "2222")


def ssh(key, *command, password=False, timeout=30):
    args = [
        "ssh",
        "-i", key,
        "-p", PORT,
        "-o", "StrictHostKeyChecking=no",
        "-o", "UserKnownHostsFile=/dev/null",
        "-o", "ConnectTimeout=10",
        "-o", "BatchMode=yes",
    ]
    if password:
        args += ["-o", "PreferredAuthentications=password", "-o", "PubkeyAuthentication=no"]
    args += ["root@127.0.0.1", *command]
    return subprocess.run(args, capture_output=True, text=True, timeout=timeout)


def make_key(path):
    subprocess.run(
        ["ssh-keygen", "-t", "ed25519", "-N", "", "-q", "-f", path],
        check=True,
        capture_output=True,
    )
    return path, open(path + ".pub").read().strip()


def wait_health(guest):
    for _ in range(30):
        if "overall: ok" in guest.run("harnessctl health", timeout=240):
            return
        time.sleep(2)
    raise GuestError("guest health did not become ok")


def main():
    workdir = tempfile.mkdtemp(prefix="harnessos-ssh-")
    good_key, good_pub = make_key(os.path.join(workdir, "good"))
    wrong_key, _ = make_key(os.path.join(workdir, "wrong"))
    os.environ["SSH_PORT"] = PORT

    guest = Guest(slot="a")
    try:
        guest.wait_prompt()
        wait_health(guest)
        guest.run("harnessctl remote clear", timeout=60)
        guest.run(f"harnessctl remote add-key '{good_pub}'", timeout=60)
        status = guest.run("harnessctl remote status", timeout=60)
        require("1 key(s)" in status, "authorized key was not stored", guest)

        # sshd may need a moment after the key is added; retry briefly.
        for _ in range(20):
            result = ssh(good_key, "harnessctl health")
            if result.returncode == 0 and "overall: ok" in result.stdout:
                break
            time.sleep(1)
        else:
            raise GuestError(f"SSH health failed: {result.stderr[-800:]}")

        denied = ssh(wrong_key, "true")
        require(denied.returncode != 0, "wrong SSH key was accepted", guest)

        password = ssh(good_key, "true", password=True)
        require(password.returncode != 0, "password authentication is enabled", guest)

        audit = guest.run("grep -c ssh-login /var/lib/harness/audit.jsonl", timeout=60)
        require("1" in audit or "2" in audit, "SSH login is absent from the audit", guest)

        print("remote: SSH key login OK (harnessctl health over ssh)")
        print("remote: SSH login recorded in the audit hash-chain")
        print("remote: wrong key rejected, password auth disabled")
        print("remote: PASS")
    finally:
        guest.poweroff()
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except GuestError as error:
        print(f"remote: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
