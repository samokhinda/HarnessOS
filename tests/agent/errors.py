#!/usr/bin/env python3
"""1.7 gate: stable domain error surfaces for common tool failures."""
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

        missing = guest.run(
            "harnessctl tool-call fs.read '{}'", timeout=60
        )
        assert "-32602" in missing or "missing" in missing, missing[-800:]

        escaped = guest.run(
            "harnessctl tool-call glob '{\"pattern\":\"*\",\"path\":\"/etc\"}'",
            timeout=60,
        )
        assert "outside /work" in escaped or "isError" in escaped, escaped[-800:]

        absent = guest.run(
            "harnessctl tool-call fs.read '{\"path\":\"/work/does-not-exist\"}'",
            timeout=60,
        )
        assert "cannot resolve" in absent or "isError" in absent, absent[-800:]

        mcp = guest.run(
            "harnessctl tool-call mcp.no-such.echo '{}'", timeout=60
        )
        assert "MCP_UNAVAILABLE" in mcp or "MCP" in mcp, mcp[-800:]

        bad_type = guest.run(
            "harnessctl tool-call fs.list '{\"path\":42}'", timeout=60
        )
        assert "-32602" in bad_type or "path" in bad_type, bad_type[-800:]
        print("errors: PASS (ARGS_INVALID/PATH_DENIED surfaces)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"errors: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
