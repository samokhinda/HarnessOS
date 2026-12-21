#!/usr/bin/env python3
"""P5 gate: revoke a child agent."""
import os
import re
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
        spawned = guest.run("harnessctl agent spawn worker-coder", timeout=180)
        match = re.search(r"a-worker[^\s\"']*", spawned)
        assert match, spawned[-1200:]
        agent = match.group(0)
        revoked = guest.run(f"harnessctl agent revoke {agent}", timeout=60)
        assert "true" in revoked.lower() or "revoke" in revoked.lower(), revoked[-1000:]
        inspect = guest.run(f"harnessctl agent inspect {agent}", timeout=60)
        assert "terminated" in inspect.lower() or "failed" in inspect.lower(), inspect[-1200:]
        print("security.revoke: PASS")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"security.revoke: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
