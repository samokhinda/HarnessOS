#!/usr/bin/env python3
"""B2 gate: native glob/grep stay under /work and return bounded results."""
import os
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402


def tool(guest, name, args, timeout=60):
    return guest.run(f"harnessctl tool-call {name} '{args}'", timeout=timeout)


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

        guest.run(
            "rm -rf /work/b2-search && mkdir -p /work/b2-search/src && "
            "printf 'alpha\\nneedle here\\n' > /work/b2-search/src/a.rs && "
            "printf 'beta\\n' > /work/b2-search/b.txt",
            timeout=60,
        )
        found = tool(guest, "glob", '{"pattern":"*.rs","path":"/work/b2-search","max":20}')
        assert "/src/a.rs" in found, found[-1000:]
        assert "b.txt" not in found, found[-1000:]

        grep = tool(guest, "grep", '{"pattern":"needle","path":"/work/b2-search"}')
        assert "a.rs" in grep and "needle here" in grep, grep[-1200:]

        ci = tool(
            guest,
            "grep",
            '{"pattern":"NEEDLE","path":"/work/b2-search","case_insensitive":true}',
        )
        assert "needle here" in ci, ci[-1200:]

        denied = tool(guest, "glob", '{"pattern":"*","path":"/etc"}')
        assert "outside /work" in denied or "isError" in denied, denied[-800:]
        print("glob_grep: PASS (glob, grep, case-insensitive, path confinement)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"glob_grep: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
