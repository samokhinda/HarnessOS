#!/usr/bin/env python3
"""B1 gate: persistent bash uses a real PTY, Ctrl-C and resize work."""
import sys
import time

import os
REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402


def call(guest, name, args, timeout=120):
    return guest.run(f"harnessctl tool-call {name} '{args}'", timeout=timeout)


def main():
    guest = Guest(slot="a", boot_timeout=300)
    try:
        guest.wait_prompt(timeout=300)
        for _ in range(60):
            health = guest.run("harnessctl health", timeout=120)
            if "toold" in health and "ok" in health:
                break
            time.sleep(2)
        else:
            raise GuestError(f"toold not ready: {health[-500:]}")

        first = call(
            guest,
            "bash",
            '{"command":"tty; stty size; cd /work; export PTYENV=ok","persistent":true}',
        )
        assert "/dev/pts/" in first, first[-1200:]
        assert "24 80" in first, first[-1200:]
        second = call(guest, "bash", '{"command":"pwd; echo $PTYENV","persistent":true}')
        assert "/work" in second and "ok" in second, second[-1200:]

        resize = call(guest, "shell_resize", '{"cols":100,"rows":30}')
        assert "100x30" in resize, resize[-500:]
        size = call(guest, "bash", '{"command":"stty size","persistent":true}')
        assert "30 100" in size, size[-800:]

        # Start a long foreground command in the PTY shell, then interrupt it
        # through the separate signal registry while send() is blocked.
        guest.run(
            "harnessctl tool-call bash '{\"command\":\"sleep 30\",\"persistent\":true}' "
            ">/tmp/pty-sleep.log 2>&1 &",
            timeout=30,
        )
        time.sleep(2)
        sig = call(guest, "shell_signal", '{"signal":"INT"}', timeout=30)
        assert "INT" in sig, sig[-500:]
        time.sleep(2)
        after = call(guest, "bash", '{"command":"echo after-interrupt","persistent":true}')
        assert "after-interrupt" in after, after[-1200:]
        print("pty: PASS (tty, size, cwd/env, resize, Ctrl-C)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"pty: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
