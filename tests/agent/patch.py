#!/usr/bin/env python3
"""1.5 gate: atomic apply_patch add/update/delete/move."""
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
            "rm -rf /work/patch-gate && mkdir -p /work/patch-gate && "
            "printf 'alpha beta gamma\\n' > /work/patch-gate/a.txt && "
            "printf 'old\\n' > /work/patch-gate/b.txt && "
            "printf 'move me\\n' > /work/patch-gate/d.txt",
            timeout=60,
        )
        patch = (
            '{"operations":['
            '{"op":"update","path":"/work/patch-gate/a.txt","old_string":"beta","new_string":"BETA"},'
            '{"op":"add","path":"/work/patch-gate/c.txt","content":"new file\\n"},'
            '{"op":"delete","path":"/work/patch-gate/b.txt"},'
            '{"op":"move","from":"/work/patch-gate/d.txt","to":"/work/patch-gate/e.txt"}'
            ']}'
        )
        result = guest.run(
            f"harnessctl tool-call apply_patch '{patch}'", timeout=120
        )
        assert "applied patch" in result, result[-1200:]
        a = guest.run("cat /work/patch-gate/a.txt", timeout=60)
        assert "alpha BETA gamma" in a, a[-500:]
        assert "old" not in guest.run("cat /work/patch-gate/b.txt 2>&1", timeout=60)
        assert "new file" in guest.run("cat /work/patch-gate/c.txt", timeout=60)
        assert "move me" in guest.run("cat /work/patch-gate/e.txt", timeout=60)

        before = guest.run("cat /work/patch-gate/a.txt", timeout=60)
        bad = guest.run(
            "harnessctl tool-call apply_patch '{\"operations\":[{\"op\":\"update\",\"path\":\"/work/patch-gate/a.txt\",\"old_string\":\"MISSING\",\"new_string\":\"x\"},{\"op\":\"add\",\"path\":\"/work/patch-gate/z.txt\",\"content\":\"z\"}]}'",
            timeout=60,
        )
        assert "not found" in bad or "old_string" in bad, bad[-800:]
        after = guest.run("cat /work/patch-gate/a.txt", timeout=60)
        assert before.strip() == after.strip(), (before, after)
        absent = guest.run(
            "test ! -e /work/patch-gate/z.txt && echo absent", timeout=60
        )
        assert "absent" in absent, absent
        print("patch: PASS (atomic add/update/delete/move + rollback)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"patch: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
