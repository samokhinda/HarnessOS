#!/usr/bin/env python3
"""Stage 1 gate: headless `harnessctl run --json` + session transcript."""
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
        health = ""
        for _ in range(100):
            health = guest.run("harnessctl health", timeout=120)
            if "overall: ok" in health:
                break
            time.sleep(3)
        else:
            raise GuestError(f"health did not become ok: {health[-600:]}")
        # Under pure TCG a single 512-token step takes minutes; the runner's
        # GUEST_TIMEOUT_SCALE already stretches this wait on slow hosts.
        output = guest.run(
            'harnessctl run --json "Reply with the single word OK"',
            timeout=900,
        )
        assert '"event":"final"' in output or '"event": "final"' in output, output[-1200:]
        assert '"answer"' in output, output[-1200:]
        listing = guest.run("ls /var/lib/harness/transcripts/*.jsonl | tail -1", timeout=60)
        assert ".jsonl" in listing, listing[-500:]
        print("headless: PASS (run --json + transcript)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"headless: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
