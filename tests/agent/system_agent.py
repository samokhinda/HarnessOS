#!/usr/bin/env python3
"""System-agent runtime gate: role socket, allowlist, ping/status."""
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
        guest.run(
            "mkdir -p /run/harness/system /var/lib/harness/system/stored; "
            "/usr/lib/harness/system-agent --role stored "
            "--socket /run/harness/system/stored.sock "
            "--state-dir /var/lib/harness/system/stored >/tmp/system-agent.log 2>&1 & "
            "sleep 1; echo started",
            timeout=30,
        )
        ping = guest.run("harnessctl system-call stored ping '{}'", timeout=60)
        assert "pong" in ping and "Stored" in ping, ping[-1000:]
        status = guest.run("harnessctl system-call stored status '{}'", timeout=60)
        assert "llm" in status and "false" in status, status[-1000:]
        listed = guest.run("harnessctl system-call stored storage.list '{}'", timeout=60)
        assert "checkpoints" in listed, listed[-1000:]
        denied = guest.run("harnessctl system-call stored audit.verify '{}'", timeout=60)
        assert "not allowed" in denied or "-32601" in denied, denied[-1000:]
        print("system-agent: PASS (role socket/allowlist/status)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"system-agent: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
