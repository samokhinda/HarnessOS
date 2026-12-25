#!/usr/bin/env python3
"""Guest gate for Stage 4 UI server contracts: public login shell, bearer
token access, session stats/goal/options, access acknowledgement, package/
trust/schedule/service/ssh/audit endpoints."""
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
    if not match:
        raise AssertionError("missing __rc in: " + out[-1200:])
    return int(match.group(1)), out


def http_get(guest, path, token=None):
    header = f"--header='X-HarnessUI-Token: {token}' " if token else ""
    return run(guest, f"wget -qO- {header}'{BASE}{path}' 2>&1", 60)


def http_post(guest, path, body, token=None, action=True):
    data = json.dumps(body, ensure_ascii=False)
    headers = [
        "--header='Content-Type: application/json'",
        f"--post-data='{data}'",
    ]
    if action:
        headers.append("--header='X-Harness-UI-Action: 1'")
    if token:
        headers.append(f"--header='X-HarnessUI-Token: {token}'")
    return run(guest, f"wget -qO- {' '.join(headers)} '{BASE}{path}' 2>&1", 60)


def expect_ok(rc, out, label, needles=()):
    assert rc == 0, f"{label}: rc={rc} output={out[-1000:]}"
    for needle in needles:
        assert needle in out, f"{label}: missing {needle!r} in {out[-1000:]}"


def main():
    guest = Guest(slot="a", boot_timeout=600)
    try:
        guest.wait_prompt(timeout=600)
        for _ in range(60):
            health = guest.run("harnessctl health", timeout=60)
            if "overall: ok" in health:
                break
            time.sleep(3)
        else:
            raise GuestError("guest health did not become ok")

        token_out = guest.run("cat /run/harness/ui.token", timeout=30)
        match = re.search(r"\b[0-9a-f]{64}\b", token_out)
        assert match, "ui token not found: " + token_out[-400:]
        token = match.group(0)

        # Public static shell loads without a cookie and carries the login UI.
        # The HTML is larger than the terminal capture, so grep inside the guest.
        rc, out = run(guest, f"wget -qO- '{BASE}/' | grep -q 'id=\"loginView\"'", 60)
        expect_ok(rc, out, "public / loginView")
        # API without a token is still gated.
        rc, out = http_get(guest, "/api/status")
        assert rc != 0 and "401" in out, f"unauthorized API was not rejected: {out[-600:]}"
        rc, out = http_post(guest, "/api/login", {"token": "wrong-token"}, action=False)
        assert rc != 0 and "401" in out, f"bad login not rejected: {out[-600:]}"
        # Login with the guest token returns the HttpOnly cookie.
        rc, out = http_post(guest, "/api/login", {"token": token}, action=False)
        assert rc == 0 and "ok" in out, f"login failed: {out[-600:]}"

        # Session stats/goal/options contracts.
        rc, out = http_post(guest, "/api/sessions/create", {"agent": "a-assistant"}, token=token)
        expect_ok(rc, out, "session create", ['"session"'])
        session = re.search(r'"session"\s*:\s*"([^"]+)"', out).group(1)
        rc, out = http_get(guest, f"/api/sessions/stats?id=a-assistant&session={session}", token)
        expect_ok(rc, out, "stats", ['"api_version"', '"tokens"', '"speed"', '"context"'])
        rc, out = http_get(guest, f"/api/sessions/goal?id=a-assistant&session={session}", token)
        expect_ok(rc, out, "goal get", ['"api_version"', '"goal"'])
        rc, out = http_post(guest, "/api/sessions/goal", {"agent": "a-assistant", "session": session, "action": "update", "objective": "Check system"}, token=token)
        expect_ok(rc, out, "goal update", ["Check system"])
        rc, out = http_post(guest, "/api/sessions/goal", {"agent": "a-assistant", "session": session, "action": "pause"}, token=token)
        expect_ok(rc, out, "goal pause", ['"paused"'])
        rc, out = http_get(guest, f"/api/sessions/options?id=a-assistant&session={session}", token)
        expect_ok(rc, out, "options get", ['"team_enabled"', '"profile"'])
        rc, out = http_post(guest, "/api/sessions/options", {"agent": "a-assistant", "session": session, "team_enabled": True}, token=token)
        expect_ok(rc, out, "options set", ['"team_enabled"'])

        # Full access requires acknowledge:true.
        rc, out = http_post(guest, "/api/access", {"session": session, "access": "full"}, token=token)
        assert rc != 0 and "400" in out, f"full access without ack not rejected: {out[-600:]}"
        rc, out = http_post(guest, "/api/access", {"session": session, "access": "full", "acknowledge": True}, token=token)
        expect_ok(rc, out, "full access ack", ['"api_version"', '"access"'])

        # Read-only admin surfaces.
        rc, out = http_get(guest, "/api/packages", token)
        expect_ok(rc, out, "packages", ['"packages"', '"counts"'])
        rc, out = http_get(guest, "/api/trust/status", token)
        expect_ok(rc, out, "trust status", ['"api_version"'])
        rc, out = http_get(guest, "/api/ssh", token)
        expect_ok(rc, out, "ssh", ['"sshd_state"', '"authorized_keys"'])
        rc, out = http_get(guest, "/api/agents/network?id=a-app-manager", token)
        expect_ok(rc, out, "agent network get", ['"network"', '"source"'])
        rc, out = http_get(guest, "/api/services", token)
        expect_ok(rc, out, "services", ['"services"', '"app_services"'])
        rc, out = http_get(guest, "/api/audit/verify", token)
        expect_ok(rc, out, "audit verify", ['"ok"'])

        rc, out = http_get(guest, "/api/schedules", token)
        expect_ok(rc, out, "schedules", ['"schedules"'])
        rc, out = http_post(guest, "/api/schedules/create", {"name": "ui-gate", "prompt": "Check system", "every_s": 3600}, token=token)
        expect_ok(rc, out, "schedule create", ['"ui-gate"'])
        schedule_id = re.search(r'"id"\s*:\s*"([^"]+)"', out)
        if schedule_id:
            sid = schedule_id.group(1)
            rc, out = http_post(guest, "/api/schedules/toggle", {"id": sid, "active": False}, token=token)
            expect_ok(rc, out, "schedule toggle", ['"api_version"'])
            rc, out = http_post(guest, "/api/schedules/remove", {"id": sid}, token=token)
            expect_ok(rc, out, "schedule remove", ['"api_version"'])

        # Cancel contract returns a structured response.
        rc, out = http_post(guest, "/api/agui/cancel", {"agent": "a-assistant", "session": session}, token=token)
        expect_ok(rc, out, "cancel", ['"cancelled"', '"session"'])

        print("ui_api: PASS (static/login/auth, stats, goal, options, access ack, packages/trust/ssh/services/schedules/audit/cancel)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, ValueError, AttributeError) as error:
        print(f"ui_api: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
