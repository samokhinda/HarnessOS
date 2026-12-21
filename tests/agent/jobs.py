#!/usr/bin/env python3
"""Stage 2 gate: background bash jobs (start -> output -> list -> kill)."""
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
        for _ in range(60):
            health = guest.run("harnessctl health", timeout=120)
            if "toold" in health and "ok" in health:
                break
            time.sleep(2)
        else:
            raise GuestError(f"toold not ready: {health[-500:]}")

        start = guest.run(
            "harnessctl tool-call bash '{\"command\":\"sleep 1; echo bg-done\",\"run_in_background\":true}'",
            timeout=120,
        )
        match = re.search(r"job-[0-9a-z-]+", start)
        assert match, start[-1000:]
        job = match.group(0)
        output = guest.run(
            f'harnessctl tool-call job_output \'{{"job_id":"{job}","wait":true,"timeout_ms":10000}}\'',
            timeout=120,
        )
        assert "bg-done" in output and "completed" in output, output[-1000:]
        listing = guest.run("harnessctl tool-call job_list '{}'", timeout=60)
        assert job in listing, listing[-1000:]

        long_job_start = guest.run(
            "harnessctl tool-call bash '{\"command\":\"sleep 30; echo never\",\"run_in_background\":true}'",
            timeout=120,
        )
        long_match = re.search(r"job-[0-9a-z-]+", long_job_start)
        assert long_match, long_job_start[-1000:]
        long_job = long_match.group(0)
        killed = guest.run(
            f'harnessctl tool-call job_kill \'{{"job_id":"{long_job}"}}\'',
            timeout=60,
        )
        assert "killed" in killed, killed[-1000:]
        print("jobs: PASS (background output/list/kill)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"jobs: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
