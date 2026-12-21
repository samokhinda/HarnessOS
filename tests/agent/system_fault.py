#!/usr/bin/env python3
"""S8 gate: audit tamper is detected by logd."""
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
        guest.run(
            "cp /var/lib/harness/audit.jsonl /tmp/audit.bak && "
            "printf '{\"seq\":999,\"hash\":\"bad\"}\\n' >> /var/lib/harness/audit.jsonl",
            timeout=30,
        )
        tampered = guest.run("harnessctl system-call logd audit.verify '{}'", timeout=60)
        assert "false" in tampered or "mismatch" in tampered, tampered[-1000:]
        guest.run("cp /tmp/audit.bak /var/lib/harness/audit.jsonl", timeout=30)
        restored = guest.run("harnessctl system-call logd audit.verify '{}'", timeout=60)
        assert "true" in restored, restored[-1000:]
        print("system-fault: PASS (tamper detected, restore verified)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"system-fault: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
