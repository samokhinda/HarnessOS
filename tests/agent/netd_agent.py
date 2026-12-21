#!/usr/bin/env python3
"""S6 gate: netd system-agent status."""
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
        status = guest.run("harnessctl system-call netd net.status '{}'", timeout=60)
        assert "interfaces" in status and "online" in status, status[-1000:]
        print("netd-agent: PASS (net.status)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"netd-agent: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
