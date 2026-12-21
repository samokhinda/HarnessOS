#!/usr/bin/env python3
"""S2 gate: stored system-agent checkpoint/restore/reflex status."""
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
        status = guest.run("harnessctl system-call stored storage.status '{}'", timeout=60)
        assert "checkpoint_dir" in status and "disk_free_bytes" in status, status[-1000:]
        guest.run(
            "rm -rf /work/stored-gate && mkdir -p /work/stored-gate && "
            "printf 'before\\n' > /work/stored-gate/a.txt && chmod -R 777 /work/stored-gate",
            timeout=60,
        )
        created = guest.run(
            "harnessctl system-call stored storage.checkpoint '{\"name\":\"agent-gate\"}'",
            timeout=180,
        )
        assert "ok" in created and "true" in created, created[-1200:]
        listing = guest.run("harnessctl system-call stored storage.list '{}'", timeout=60)
        assert "agent-gate" in listing, listing[-1000:]
        guest.run("printf 'after\\n' > /work/stored-gate/a.txt", timeout=60)
        restored = guest.run(
            "harnessctl system-call stored storage.restore '{\"name\":\"agent-gate\"}'",
            timeout=180,
        )
        assert "ok" in restored and "true" in restored, restored[-1200:]
        content = guest.run("cat /work/stored-gate/a.txt", timeout=60)
        assert "before" in content, content[-800:]
        health = guest.run("cat /var/lib/harness/system/stored/health.json", timeout=60)
        assert "degraded" in health, health[-800:]
        print("stored-agent: PASS (status/checkpoint/restore/reflex)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"stored-agent: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
