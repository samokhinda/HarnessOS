#!/usr/bin/env python3
"""P0-1.4 gate: fs.read version + expected_version write check."""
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
        guest.run("rm -rf /work/observe-gate && mkdir -p /work/observe-gate && chmod 777 /work/observe-gate", timeout=60)
        guest.run(
            "harnessctl tool-call fs.write '{\"path\":\"/work/observe-gate/a.txt\",\"content\":\"one\"}'",
            timeout=60,
        )
        read = guest.run(
            "harnessctl tool-call fs.read '{\"path\":\"/work/observe-gate/a.txt\"}'",
            timeout=60,
        )
        match = re.search(r"sha256:([0-9a-f]{64})", read)
        assert match, read[-1200:]
        version = "sha256:" + match.group(1)
        wrote = guest.run(
            "harnessctl tool-call fs.write '{\"path\":\"/work/observe-gate/a.txt\",\"content\":\"two\",\"expected_version\":\"%s\"}'"
            % version,
            timeout=60,
        )
        assert "wrote" in wrote, wrote[-1000:]
        stale = guest.run(
            "harnessctl tool-call fs.write '{\"path\":\"/work/observe-gate/a.txt\",\"content\":\"three\",\"expected_version\":\"%s\"}'"
            % version,
            timeout=60,
        )
        assert "FS_STALE_VERSION" in stale or "stale" in stale.lower(), stale[-1000:]
        print("observation: PASS (version marker + stale expected_version)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"observation: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
