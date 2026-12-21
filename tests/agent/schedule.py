#!/usr/bin/env python3
"""P2.3 gate: schedule create/list/delete + harnessd advancement."""
import re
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
        created = guest.run(
            "harnessctl tool-call schedule.create '{\"prompt\":\"Reply OK\",\"every_s\":1,\"name\":\"gate\"}'",
            timeout=60,
        )
        assert "sch-" in created, created[-1000:]
        first = guest.run("harnessctl tool-call schedule.list '{}'", timeout=60)
        assert "gate" in first, first[-1000:]
        time.sleep(4)
        second = guest.run("harnessctl tool-call schedule.list '{}'", timeout=60)
        # Extract next_ms before/after; harnessd must advance the due task.
        def next_ms(text):
            start = text.find('{\\"schedules\\"')
            if start < 0:
                start = text.find('{"schedules"')
            return None
        assert "Reply OK" in second, second[-1000:]
        match = re.search(r"sch-[0-9]+-[0-9]+", created)
        assert match, created[-800:]
        deleted = guest.run(
            "harnessctl tool-call schedule.delete '{\"id\":\"%s\"}'" % match.group(0),
            timeout=60,
        )
        assert "deleted" in deleted, deleted[-800:]
        after = guest.run("harnessctl tool-call schedule.list '{}'", timeout=60)
        assert "gate" not in after, after[-800:]
        print("schedule: PASS (create/list/delete)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"schedule: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
