#!/usr/bin/env python3
"""P2.1 gate: skill.list + progressive skill loading."""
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
        listing = guest.run("harnessctl tool-call skill.list '{}'", timeout=60)
        assert "harnessos-basics" in listing, listing[-1200:]
        loaded = guest.run(
            "harnessctl tool-call skill '{\"name\":\"harnessos-basics\"}'", timeout=60
        )
        assert "HarnessOS basics" in loaded, loaded[-1200:]
        assert "apply_patch" in loaded, loaded[-1200:]
        bad = guest.run(
            "harnessctl tool-call skill '{\"name\":\"../etc/passwd\"}'", timeout=60
        )
        assert "isError" in bad or "skill name" in bad, bad[-800:]
        print("skill: PASS (list/load/confinement)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"skill: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
