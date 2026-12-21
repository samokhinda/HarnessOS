#!/usr/bin/env python3
"""P3 MVP gate: storage.status/list/checkpoint/restore."""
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
            "rm -rf /work/storage-gate && mkdir -p /work/storage-gate && "
            "printf 'before\\n' > /work/storage-gate/a.txt && chmod -R 777 /work/storage-gate",
            timeout=60,
        )
        status = guest.run("harnessctl tool-call storage.status '{}'", timeout=60)
        assert "checkpoint_dir" in status, status[-1000:]
        created = guest.run(
            "harnessctl tool-call storage.checkpoint '{\"name\":\"gate\"}'",
            timeout=180,
        )
        assert "checkpoint" in created.lower(), created[-1200:]
        listing = guest.run("harnessctl tool-call storage.list '{}'", timeout=60)
        assert "gate" in listing, listing[-1000:]
        guest.run("printf 'after\\n' > /work/storage-gate/a.txt", timeout=60)
        restored = guest.run(
            "harnessctl tool-call storage.restore '{\"name\":\"gate\"}'",
            timeout=180,
        )
        assert "restored" in restored.lower() or "checkpoint" in restored.lower(), restored[-1200:]
        content = guest.run("cat /work/storage-gate/a.txt", timeout=60)
        assert "before" in content, content[-800:]
        print("storage: PASS (status/list/checkpoint/restore)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"storage: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
