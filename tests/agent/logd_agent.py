#!/usr/bin/env python3
"""S3 gate: logd system-agent verify/tail/export."""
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
        verify = guest.run("harnessctl system-call logd audit.verify '{}'", timeout=60)
        assert "ok" in verify and "true" in verify, verify[-1000:]
        tail = guest.run("harnessctl system-call logd audit.tail '{\"limit\":5}'", timeout=60)
        assert "events" in tail, tail[-1000:]
        export = guest.run("harnessctl system-call logd audit.export '{}'", timeout=60)
        assert "events" in export, export[-1000:]
        rotate = guest.run("harnessctl system-call logd audit.rotate '{}'", timeout=60)
        assert "-32003" in rotate or "approval" in rotate, rotate[-1000:]
        print("logd-agent: PASS (verify/tail/export/rotate-gate)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"logd-agent: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
