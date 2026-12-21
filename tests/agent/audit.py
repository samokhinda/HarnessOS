#!/usr/bin/env python3
"""P4 MVP gate: audit verify/tail/export."""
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
        verify = guest.run("harnessctl tool-call audit.verify '{}'", timeout=60)
        assert "ok" in verify and "true" in verify, verify[-1000:]
        tail = guest.run("harnessctl tool-call audit.tail '{\"limit\":5}'", timeout=60)
        assert "events" in tail, tail[-1000:]
        export = guest.run("harnessctl tool-call audit.export '{}'", timeout=60)
        assert "events" in export, export[-1000:]
        print("audit: PASS (verify/tail/export)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"audit: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
