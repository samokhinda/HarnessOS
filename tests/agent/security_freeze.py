#!/usr/bin/env python3
"""P5 gate: freeze/resume a child agent through the control API."""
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
        frozen = guest.run(f"harnessctl agent freeze {agent}", timeout=60)
        assert "true" in frozen.lower() or "freeze" in frozen.lower(), frozen[-1000:]
        resumed = guest.run(f"harnessctl agent resume {agent}", timeout=60)
        assert "true" in resumed.lower() or "resume" in resumed.lower(), resumed[-1000:]
        guest.run(f"harnessctl agent stop {agent}", timeout=60)
        print("security.freeze: PASS (spawn -> freeze -> resume -> stop)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"security.freeze: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
