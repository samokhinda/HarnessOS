#!/usr/bin/env python3
"""A1.1 gate: oversized bash output is spilled and retrievable via fs.read."""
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
        command = "i=0; while [ $i -lt 1500 ]; do echo SPILL-LINE-xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx; i=$((i+1)); done; echo SPILL-END"
        output = guest.run(
            f"harnessctl tool-call bash '{__import__('json').dumps({'command': command})}'",
            timeout=180,
        )
        assert "full output:" in output, output[-1500:]
        match = re.search(r"/work/.harness/spill/[^ )]+", output)
        assert match, output[-1500:]
        path = match.group(0)
        read = guest.run(
            f"harnessctl tool-call fs.read '{__import__('json').dumps({'path': path, 'limit': 2000})}'",
            timeout=120,
        )
        assert "SPILL-END" in read, read[-1200:]
        assert "SPILL-LINE" in read, read[-1200:]
        print("spill: PASS (oversized bash output spilled and readable)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"spill: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
