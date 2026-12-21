#!/usr/bin/env python3
"""P2.2 gate: session goal set/status/clear."""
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
        for _ in range(90):
            health = guest.run("harnessctl health", timeout=120)
            if "overall: ok" in health:
                break
            time.sleep(3)
        else:
            raise GuestError(f"health did not become ok: {health[-600:]}")
        set_result = guest.run(
            "harnessctl tool-call goal.set '{\"objective\":\"finish P2\",\"max_rounds\":5}'",
            timeout=60,
        )
        assert "finish P2" in set_result, set_result[-1000:]
        status = guest.run("harnessctl tool-call goal.status '{}'", timeout=60)
        assert "finish P2" in status and "5" in status, status[-1000:]
        cleared = guest.run("harnessctl tool-call goal.clear '{}'", timeout=60)
        assert "active" in cleared, cleared[-800:]
        after = guest.run("harnessctl tool-call goal.status '{}'", timeout=60)
        assert "active" in after and "false" in after, after[-800:]
        print("goal: PASS (set/status/clear)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"goal: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
