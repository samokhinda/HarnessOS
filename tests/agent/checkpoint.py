#!/usr/bin/env python3
"""Stage 1 gate: checkpoint create -> edit -> restore /work."""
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
        guest.run("rm -rf /var/lib/harness/checkpoints/cp-gate", timeout=60)
        created = guest.run(
            "harnessctl tool-call fs.write '{\"path\":\"/work/cp-gate.txt\",\"content\":\"before\"}'",
            timeout=120,
        )
        assert "wrote" in created, created[-800:]
        checkpoint = guest.run(
            "harnessctl checkpoint create --name cp-gate",
            timeout=60,
        )
        assert "checkpoint:" in checkpoint, checkpoint[-800:]
        edited = guest.run(
            "harnessctl tool-call fs.edit '{\"path\":\"/work/cp-gate.txt\",\"old_string\":\"before\",\"new_string\":\"after\"}'",
            timeout=120,
        )
        assert "edited" in edited, edited[-800:]
        restored = guest.run(
            "harnessctl checkpoint restore cp-gate --force",
            timeout=60,
        )
        assert "restored" in restored, restored[-800:]
        content = guest.run("cat /work/cp-gate.txt", timeout=60)
        assert "before" in content and "after" not in content, content[-500:]
        print("checkpoint: PASS (create -> edit -> restore)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"checkpoint: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
