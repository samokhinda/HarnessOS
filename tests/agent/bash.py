#!/usr/bin/env python3
"""Stage 1 gate: native bash executor (A) and its sandbox boundary."""
import os
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402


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

        out = guest.run(
            "harnessctl tool-call bash '{\"command\":\"echo shell-ok; pwd; ls /work\"}'",
            timeout=120,
        )
        assert "shell-ok" in out, out[-1000:]
        assert "/work" in out, out[-1000:]
        assert "[exit code: 0]" in out, out[-1000:]

        written = guest.run(
            "harnessctl tool-call bash '{\"command\":\"echo from-shell > /work/bash-gate.txt\"}'",
            timeout=120,
        )
        assert "[exit code: 0]" in written, written[-1000:]
        content = guest.run("cat /work/bash-gate.txt", timeout=60)
        assert "from-shell" in content, content[-500:]

        denied = guest.run(
            "harnessctl tool-call bash '{\"command\":\"cat /etc/passwd\"}'",
            timeout=120,
        )
        assert (
            "Permission denied" in denied
            or "[exit code: 1]" in denied
            or "[exit code: 126]" in denied
        ), denied[-1000:]
        print("bash: PASS (exec, /work write, /etc denied)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"bash: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
