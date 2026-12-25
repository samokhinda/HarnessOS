#!/usr/bin/env python3
"""Guest gate for the per-agent network override endpoint (specific and *)."""
import json
import os
import re
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402

BASE = "http://127.0.0.1:8090"


def run(guest, command, timeout=90):
    out = guest.run(f"{command}; echo __rc=$?", timeout=timeout)
    match = re.search(r"__rc=(\d+)", out)
    assert match, out[-1000:]
    return int(match.group(1)), out


def get(guest, path, token):
    return run(guest, f"wget -qO- --header='X-HarnessUI-Token: {token}' '{BASE}{path}' 2>&1", 60)


def post(guest, path, body, token):
    data = json.dumps(body, ensure_ascii=False)
    return run(
        guest,
        "wget -qO- --header='Content-Type: application/json' "
        f"--header='X-Harness-UI-Action: 1' --header='X-HarnessUI-Token: {token}' "
        f"--post-data='{data}' '{BASE}{path}' 2>&1",
        60,
    )


def main():
    guest = Guest(slot="a", boot_timeout=600)
    try:
        guest.wait_prompt(timeout=600)
        for _ in range(60):
            if "overall: ok" in guest.run("harnessctl health", timeout=60):
                break
            time.sleep(3)
        else:
            raise GuestError("guest health did not become ok")
        token_out = guest.run("cat /run/harness/ui.token", timeout=30)
        token = re.search(r"\b[0-9a-f]{64}\b", token_out).group(0)

        rc, out = get(guest, "/api/agents/network?id=a-app-manager", token)
        assert rc == 0 and '"network"' in out and '"source"' in out, out[-800:]
        rc, out = post(guest, "/api/agents/network", {"id": "a-app-manager", "network": ["*"]}, token)
        assert rc == 0 and '"*"' in out and '"source":"override"' in out, out[-1200:]
        rc, out = post(guest, "/api/agents/network", {"id": "a-app-manager", "network": ["static.rust-lang.org:443", "wttr.in:443"]}, token)
        assert rc == 0 and "static.rust-lang.org:443" in out, out[-1200:]
        rc, out = get(guest, "/api/agents/network?id=a-app-manager", token)
        assert rc == 0 and "static.rust-lang.org:443" in out and '"source":"override"' in out, out[-1000:]
        # Leave the test image in deny-all override state, matching the manifest default.
        rc, out = post(guest, "/api/agents/network", {"id": "a-app-manager", "network": []}, token)
        assert rc == 0 and '"network":[]' in out, out[-1000:]
        print("network_api: PASS (specific entries, wildcard *, override persistence)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, ValueError, AttributeError) as error:
        print(f"network_api: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
