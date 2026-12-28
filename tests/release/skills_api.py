#!/usr/bin/env python3
"""Guest gate for per-agent skill allowlists: API, persisted override and token."""
import json
import os
import re
import shlex
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402

BASE = "http://127.0.0.1:8090"


def run(guest, command, timeout=90):
    out = guest.run(f"{command}; echo __rc=$?", timeout=timeout)
    match = re.search(r"__rc=(\d+)", out)
    assert match, out[-1200:]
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
        last_health = ""
        for _ in range(180):
            last_health = guest.run("harnessctl health", timeout=60)
            if "overall: ok" in last_health:
                break
            time.sleep(3)
        else:
            raise GuestError("guest health did not become ok: " + last_health[-1000:])
        token_out = guest.run("cat /run/harness/ui.token", timeout=30)
        token = re.search(r"\b[0-9a-f]{64}\b", token_out).group(0)

        rc, out = get(guest, "/api/agents/skills?id=a-assistant", token)
        assert rc == 0 and '"available"' in out and "harnessos-basics" in out, out[-1200:]

        rc, out = post(guest, "/api/agents/skills", {"id": "a-assistant", "skills": ["*"]}, token)
        assert rc == 0 and '"*"' in out, out[-1200:]
        rc, out = post(guest, "/api/agents/skills", {"id": "a-assistant", "skills": ["harnessos-basics"]}, token)
        assert rc == 0 and "harnessos-basics" in out, out[-1200:]
        # Refresh token after the restart and verify the minted allowlist.
        rc, out = run(guest, "cat /var/lib/harness/agents/a-assistant/agent.token", 60)
        assert rc == 0, out[-800:]
        match = re.search(r"([0-9a-f]{40,})\.[0-9a-f]{40,}", out)
        assert match, "token payload not found: " + out[-400:]
        payload = json.loads(bytes.fromhex(match.group(1)).decode())
        assert payload.get("skills") == ["harnessos-basics"], payload.get("skills")
        rc, out = get(guest, "/api/agents/skills?id=a-assistant", token)
        assert rc == 0 and '"source":"override"' in out and "harnessos-basics" in out, out[-1200:]

        # Operator-managed system skills: create, list, delete.
        rc, out = post(guest, "/api/skills", {
            "name": "gate-test-skill",
            "description": "created by the guest gate",
            "content": "Use this skill only in the guest gate.",
        }, token)
        assert rc == 0 and "gate-test-skill" in out, out[-1200:]
        rc, out = get(guest, "/api/skills", token)
        assert rc == 0 and "gate-test-skill" in out and "harnessos-basics" in out, out[-1200:]
        payload = '{"name":"gate-test-skill"}'
        delete = (
            "printf 'DELETE /api/skills HTTP/1.1\\r\\nHost: 127.0.0.1\\r\\n"
            f"X-HarnessUI-Token: {token}\\r\\nX-Harness-UI-Action: 1\\r\\n"
            "Content-Type: application/json\\r\\n"
            f"Content-Length: {len(payload)}\\r\\nConnection: close\\r\\n\\r\\n{payload}' "
            "| nc -w 5 127.0.0.1 8090 2>&1"
        )
        rc, out = run(guest, delete, 60)
        assert rc == 0 and "deleted" in out, out[-1200:]

        # Explicit operator developer policy (not implied by Full Access).
        policy = {
            "developer": True,
            "build": True,
            "package_install": ["agent", "tool", "runtime"],
            "package_sign": ["agent", "tool", "runtime"],
            "mcp_servers": ["mcp-demo"],
            "app_network": [],
            "app_tools": [],
            "app_runtimes": [],
            "app_services": True,
        }
        rc, out = post(guest, "/api/agents/policy", {"id": "a-app-manager", "policy": policy}, token)
        assert rc == 0 and '"developer":true' in out, out[-1200:]
        rc, out = get(guest, "/api/agents/policy?id=a-app-manager", token)
        assert rc == 0 and '"mcp-demo"' in out and '"package_sign"' in out, out[-1200:]

        # app-manager is installed but not started by default; start it so its
        # token exists for the developer IPC tools.
        rc, out = run(guest, "harnessctl agent spawn a-app-manager", 120)
        assert rc == 0, out[-1200:]
        for _ in range(30):
            rc, out = run(guest, "test -f /var/lib/harness/agents/a-app-manager/agent.token", 30)
            if rc == 0:
                break
            time.sleep(1)
        else:
            raise GuestError("a-app-manager token did not appear")

        # End-to-end developer flow: build in the sandbox, sign via the root
        # service, install the signed runtime in user scope and run it.
        build_sh = (
            "set -e\n"
            "mkdir -p \"$HARNESS_BUILD_OUT/payload/bin\"\n"
            "printf '{\"name\":\"gate-rt\",\"version\":\"0.1.0\"}\\n' "
            "> \"$HARNESS_BUILD_OUT/payload/runtime.json\"\n"
            "printf '#!/bin/sh\\necho gate-runtime-ok\\n' "
            "> \"$HARNESS_BUILD_OUT/payload/bin/gate-rt\"\n"
            "chmod +x \"$HARNESS_BUILD_OUT/payload/bin/gate-rt\"\n"
            "tar -czf \"$HARNESS_BUILD_OUT/gate-rt.runtime\" -C \"$HARNESS_BUILD_OUT/payload\" runtime.json bin\n"
        )
        script_lines = build_sh.splitlines()
        write_cmd = (
            "mkdir -p /work/devtest && printf '%s\\n' "
            + " ".join(shlex.quote(line) for line in script_lines)
            + " > /work/devtest/build.sh && chmod +x /work/devtest/build.sh"
        )
        rc, out = run(guest, write_cmd, 60)
        assert rc == 0, out[-1200:]
        rc, out = run(
            guest,
            "harnessctl agent ipc a-app-manager dev.build "
            "'{\"source_dir\":\"/work/devtest\",\"kind\":\"runtime\",\"name\":\"gate-rt\",\"version\":\"0.1.0\",\"command\":\"bash build.sh\"}'",
            300,
        )
        assert rc == 0 and '"ok": true' in out and '"exit_code": 0' in out, out[-2000:]
        artifact = "/work/build/a-app-manager/gate-rt-0.1.0/gate-rt.runtime"
        rc, out = run(
            guest,
            "harnessctl agent ipc a-app-manager pkg.sign "
            f"'{{\"kind\":\"runtime\",\"path\":\"{artifact}\"}}'",
            120,
        )
        assert rc == 0 and '"key_id": "runtime-a-app-manager"' in out, out[-2000:]
        rc, out = run(
            guest,
            f"harnessctl agent ipc a-app-manager dev.install '{{\"path\":\"{artifact}\"}}'",
            120,
        )
        assert rc == 0 and '"kind": "runtime"' in out and '"installed": true' in out, out[-2000:]
        rc, out = run(
            guest,
            "/var/lib/harness/runtimes/gate-rt/0.1.0/bin/gate-rt",
            30,
        )
        assert rc == 0 and "gate-runtime-ok" in out, out[-800:]

        rc, out = post(guest, "/api/agents/skills", {"id": "a-assistant", "skills": ["*"]}, token)
        assert rc == 0 and '"*"' in out, out[-1200:]
        print("skills_api: PASS (skills, policy, build->sign->install runtime)")
        guest.run("sync", timeout=30)
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, ValueError, AttributeError) as error:
        print(f"skills_api: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
