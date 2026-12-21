#!/usr/bin/env python3
"""P1 memory gate: durable key/value notes under /work/.harness/memory."""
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
        wrote = guest.run(
            "harnessctl tool-call memory.write '{\"key\":\"project-note\",\"content\":\"remember this\"}'",
            timeout=60,
        )
        assert "memory written" in wrote, wrote[-800:]
        read = guest.run(
            "harnessctl tool-call memory.read '{\"key\":\"project-note\"}'",
            timeout=60,
        )
        assert "remember this" in read, read[-800:]
        bad = guest.run(
            "harnessctl tool-call memory.read '{\"key\":\"../secret\"}'",
            timeout=60,
        )
        assert "isError" in bad or "key" in bad, bad[-800:]
        print("memory: PASS (write/read; key confinement)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"memory: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
