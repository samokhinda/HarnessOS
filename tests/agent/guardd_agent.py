#!/usr/bin/env python3
"""S4 gate: guardd system-agent status/allowlist."""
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
        time.sleep(2)
        status = guest.run("harnessctl system-call guardd security.status '{}'", timeout=60)
        assert "agents" in status and "caps_enforced" in status, status[-1000:]
        denied = guest.run("harnessctl system-call guardd audit.verify '{}'", timeout=60)
        assert "not allowed" in denied, denied[-800:]
        health = guest.run("cat /var/lib/harness/system/guardd/health.json", timeout=60)
        assert "degraded" in health, health[-800:]
        print("guardd-agent: PASS (status/caps/allowlist/health)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"guardd-agent: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
