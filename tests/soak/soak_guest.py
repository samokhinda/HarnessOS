#!/usr/bin/env python3
"""Guest soak: hammer toold inside a running HarnessOS guest.

Boots the guest once, runs N tool calls through harnessctl, then checks health
and the audit chain. For a 72h run use a large ITER and run it under a
supervisor (the script is stateless).

    ITER=200 ./tests/soak/soak_guest.py
"""

import os
import re
import sys

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "guest"))

from runner import Guest, GuestError, require  # noqa: E402

ITER = int(os.environ.get("ITER", "200"))


def main():
    guest = Guest(slot=os.environ.get("SLOT", "a"))
    try:
        guest.wait_prompt()
        healthy = False
        for _ in range(20):
            health = guest.run("harnessctl health", timeout=240)
            if "overall: ok" in health:
                healthy = True
                break
            guest.run("sleep 2")
        require(healthy, "health is not ok before soak", guest)

        script = (
            f"i=0; fail=0; while [ $i -lt {ITER} ]; do "
            "harnessctl tool-call calc '{\"expression\":\"17*23\"}' >/dev/null 2>&1 "
            "|| fail=$((fail+1)); i=$((i+1)); done; echo SOAK_DONE fail=$fail"
        )
        result = guest.run(script, timeout=max(600, ITER * 5))
        match = re.search(r"SOAK_DONE fail=(\d+)", result)
        require(match is not None, "soak loop produced no result marker", guest)
        failures = int(match.group(1))
        require(failures == 0, f"soak had {failures} failed tool calls", guest)

        memory = guest.run("grep MemAvailable /proc/meminfo")
        mem_match = re.search(r"MemAvailable:\s+\d+\s+kB", memory)
        verify = guest.run("harnessctl logs --verify")
        require("hash-chain OK" in verify, "audit chain broken after soak", guest)

        print(f"soak-guest: iterations={ITER} failures=0")
        if mem_match:
            print(f"soak-guest: {mem_match.group(0)}")
        print("soak-guest: PASS")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except GuestError as error:
        print(f"soak-guest: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
