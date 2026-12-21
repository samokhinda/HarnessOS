#!/usr/bin/env python3
"""P6 MVP gate: update.status/list/verify (read-only staging)."""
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
        guest.run("printf 'artifact\\n' > /work/update-gate.bin", timeout=30)
        status = guest.run("harnessctl tool-call update.status '{}'", timeout=60)
        assert "root" in status and "kernel" in status, status[-1000:]
        listing = guest.run("harnessctl tool-call update.list '{}'", timeout=60)
        assert "staged" in listing, listing[-800:]
        verify = guest.run(
            "harnessctl tool-call update.verify '{\"path\":\"/work/update-gate.bin\"}'",
            timeout=60,
        )
        assert "sha256" in verify, verify[-800:]
        print("update: PASS (status/list/verify)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"update: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
