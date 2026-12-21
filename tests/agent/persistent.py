#!/usr/bin/env python3
"""Stage 2 gate: persistent bash shell keeps cwd/env across calls."""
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

        first = guest.run(
            "harnessctl tool-call bash '{\"command\":\"cd /work; export FOO=bar\",\"persistent\":true}'",
            timeout=120,
        )
        assert "[exit code: 0]" in first, first[-1000:]
        second = guest.run(
            "harnessctl tool-call bash '{\"command\":\"pwd; echo $FOO\",\"persistent\":true}'",
            timeout=120,
        )
        assert "/work" in second and "bar" in second, second[-1000:]
        print("persistent: PASS (cwd + env survive calls)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"persistent: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
