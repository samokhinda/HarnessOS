#!/usr/bin/env python3
"""Stage 1 gate: fs.write + fs.edit under the shared workspace uid."""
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
        for _ in range(60):
            health = guest.run("harnessctl health", timeout=120)
            if "toold" in health and "ok" in health:
                break
            time.sleep(2)
        else:
            raise GuestError(f"toold not ready: {health[-500:]}")

        created = guest.run(
            "harnessctl tool-call fs.write '{\"path\":\"/work/edit-gate.txt\",\"content\":\"alpha beta gamma\"}'",
            timeout=120,
        )
        assert "wrote" in created, created[-800:]
        edited = guest.run(
            "harnessctl tool-call fs.edit '{\"path\":\"/work/edit-gate.txt\",\"old_string\":\"beta\",\"new_string\":\"BETA\"}'",
            timeout=120,
        )
        assert "edited /work/edit-gate.txt" in edited, edited[-800:]
        content = guest.run("cat /work/edit-gate.txt", timeout=60)
        assert "alpha BETA gamma" in content, content[-500:]
        print("fs.edit: PASS (write -> exact edit -> read)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"fs.edit: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
