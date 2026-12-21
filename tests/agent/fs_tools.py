#!/usr/bin/env python3
"""1.2 gate: fs.list native directory listing."""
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
            "rm -rf /work/fs-list-gate && mkdir -p /work/fs-list-gate/sub && "
            "printf 'hello\\n' > /work/fs-list-gate/a.txt",
            timeout=60,
        )
        listing = guest.run(
            "harnessctl tool-call fs.list '{\"path\":\"/work/fs-list-gate\"}'",
            timeout=60,
        )
        assert "a.txt" in listing and "sub" in listing, listing[-1000:]
        assert "dir" in listing, listing[-1000:]
        mkdir = guest.run(
            "harnessctl tool-call fs.mkdir '{\"path\":\"/work/fs-list-gate/newdir\"}'",
            timeout=60,
        )
        assert "created directory" in mkdir, mkdir[-800:]
        moved = guest.run(
            "harnessctl tool-call fs.move '{\"from\":\"/work/fs-list-gate/a.txt\",\"to\":\"/work/fs-list-gate/newdir/a.txt\"}'",
            timeout=60,
        )
        assert "moved" in moved, moved[-800:]
        moved_dir = guest.run(
            "harnessctl tool-call fs.list '{\"path\":\"/work/fs-list-gate/newdir\"}'",
            timeout=60,
        )
        assert "a.txt" in moved_dir, moved_dir[-800:]
        deleted = guest.run(
            "harnessctl tool-call fs.delete '{\"path\":\"/work/fs-list-gate/newdir/a.txt\"}'",
            timeout=60,
        )
        assert "deleted" in deleted, deleted[-800:]
        rmdir = guest.run(
            "harnessctl tool-call fs.delete '{\"path\":\"/work/fs-list-gate/newdir\"}'",
            timeout=60,
        )
        assert "deleted" in rmdir, rmdir[-800:]
        denied = guest.run(
            "harnessctl tool-call fs.list '{\"path\":\"/etc\"}'",
            timeout=60,
        )
        assert "outside /work" in denied or "isError" in denied, denied[-800:]
        print("fs.list: PASS (list/mkdir/move/delete; path confinement)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"fs.list: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
