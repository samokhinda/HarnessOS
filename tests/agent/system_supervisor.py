#!/usr/bin/env python3
"""S1 gate: harnessd supervises all system-agent roles."""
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
        for role in ["stored", "logd", "guardd", "updated", "netd"]:
            status = guest.run(f"harnessctl system-call {role} status '{{}}'", timeout=60)
            assert "llm" in status and "false" in status, (role, status[-800:])
        denied = guest.run("harnessctl system-call stored audit.verify '{}'", timeout=60)
        assert "not allowed" in denied, denied[-800:]
        print("system-supervisor: PASS (5 roles, allowlist)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"system-supervisor: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
