#!/usr/bin/env python3
"""S5 gate: updated system-agent status/verify/stage."""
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
        guest.run("printf 'ota\\n' > /work/ota-gate.bin", timeout=30)
        status = guest.run("harnessctl system-call updated update.status '{}'", timeout=60)
        assert "root" in status and "staged" in status, status[-1000:]
        verify = guest.run("harnessctl system-call updated update.verify '{\"path\":\"/work/ota-gate.bin\"}'", timeout=60)
        assert "sha256" in verify, verify[-800:]
        staged = guest.run("harnessctl system-call updated update.stage '{\"path\":\"/work/ota-gate.bin\"}'", timeout=60)
        assert "staged" in staged, staged[-800:]
        listing = guest.run("harnessctl system-call updated update.list '{}'", timeout=60)
        assert "ota-gate.bin" in listing, listing[-800:]
        print("updated-agent: PASS (status/verify/stage)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"updated-agent: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
