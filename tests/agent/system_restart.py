#!/usr/bin/env python3
"""S8 gate: supervisor restarts a killed system-agent role."""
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
        before = guest.run("harnessctl system-call stored status '{}'", timeout=60)
        assert "Stored" in before, before[-800:]
        killed = guest.run(
            "for p in /proc/[0-9]*; do "
            "cmd=$(tr '\\0' ' ' < $p/cmdline 2>/dev/null); "
            "case \"$cmd\" in *'--role stored'*) kill ${p##*/};; esac; "
            "done; echo killed",
            timeout=30,
        )
        assert "killed" in killed, killed[-500:]
        time.sleep(4)
        after = guest.run("harnessctl system-call stored status '{}'", timeout=60)
        assert "Stored" in after, after[-800:]
        print("system-restart: PASS (killed role restarted)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"system-restart: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
