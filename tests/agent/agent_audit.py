#!/usr/bin/env python3
"""Gate: agentd events in the trusted hash-chain + destructive direct-call approval.

Deterministic (no model generation): drives agentd through the UI broker.

  1. boot, health ok;
  2. POST /api/access sets a session access mode -> agentd `access.mode` event;
  3. audit.tail contains `agent:a-assistant:s-audit` with `access.mode`;
  4. audit.verify = ok (the chain still verifies with agent-reported events);
  5. POST /api/tool/call storage.cleanup -> `approval_required` (catalog flag is
     the source of truth even for a tool missing from harness.toml);
  6. switching the session to Full does not bypass the irreversible tool;
  7. a routine tool (calc) still runs through the same direct path.

Run it through `make docker-agent-audit-test` (private image copies).
"""
import json
import os
import re
import shutil
import sys
import tempfile
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
OUT = os.environ.get("OUT_DIR", os.path.join(REPO, "image", "out"))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402


def main():
    copies = {}
    for name in ("models.img", "harnessos.img", "state.img"):
        source = os.path.join(OUT, name)
        if not os.path.exists(source):
            raise GuestError(f"missing artifact: {source}")
        copies[name] = tempfile.mktemp(prefix="harness-audit-" + name + "-", suffix=".img")
        shutil.copyfile(source, copies[name])
    guest = Guest(
        slot="a",
        boot_timeout=300,
        env={
            "HARNESSOS_MODEL_IMG": copies["models.img"],
            "HARNESSOS_DISK": copies["harnessos.img"],
            "HARNESSOS_STATE_IMG": copies["state.img"],
        },
    )

    def run(cmd, timeout=120):
        out = guest.run(cmd, timeout=timeout)
        assert out.strip(), f"empty output for: {cmd}"
        return out

    try:
        guest.wait_prompt(timeout=300)
        for _ in range(120):
            health = guest.run("harnessctl health", timeout=60)
            if "overall: ok" in health:
                break
            time.sleep(2)
        else:
            raise GuestError(f"health did not become ok: {health[-600:]}")

        token = ""
        for _ in range(30):
            match = re.search(r"[0-9a-f]{64}", run("cat /run/harness/ui.token 2>/dev/null", 30))
            if match:
                token = match.group(0)
                break
            time.sleep(1)
        assert token, "ui token missing"

        def post(path, payload):
            data = json.dumps(payload).replace("'", "'\\''")
            return run(
                "wget -qO- --header='Content-Type: application/json' "
                "--header='X-Harness-UI-Action: 1' "
                f'--post-data=\'{data}\' '
                f'"http://127.0.0.1:8090{path}?token={token}" 2>&1 || true',
                timeout=90,
            )

        # 2. Agent-reported event into the hash-chain.
        access = post("/api/access", {"session": "s-audit", "access": "full", "acknowledge": True})
        assert "full" in access, access[-600:]

        tail = run("harnessctl tool-call audit.tail '{\"limit\":200}'", timeout=60)
        assert "agent:a-assistant:s-audit" in tail, tail[-1200:]
        assert "access.mode" in tail, tail[-1200:]
        verify = run("harnessctl tool-call audit.verify '{}'", timeout=60)
        # The tool result is JSON-encoded inside a JSON envelope, so the
        # boolean appears as `\"ok\":true` in the raw output.
        assert "ok" in verify and "true" in verify, verify[-600:]

        # 5. Irreversible tool via direct call: approval_required.
        cleanup = post(
            "/api/tool/call",
            {"session": "s-admin", "tool": "storage.cleanup", "arguments": {}},
        )
        assert "approval_required" in cleanup, cleanup[-800:]

        # 6. Full access must not bypass the irreversible gate.
        run(
            "wget -qO- --header='Content-Type: application/json' "
            "--header='X-Harness-UI-Action: 1' "
            '--post-data=\'{"session":"s-admin","access":"full","acknowledge":true}\' '
            f'"http://127.0.0.1:8090/api/access?token={token}" 2>&1 || true',
            timeout=60,
        )
        cleanup = post(
            "/api/tool/call",
            {"session": "s-admin", "tool": "storage.cleanup", "arguments": {}},
        )
        assert "approval_required" in cleanup, cleanup[-800:]

        # 7. Routine tool still runs through the same path.
        calc = post(
            "/api/tool/call",
            {"session": "s-admin", "tool": "calc", "arguments": {"expression": "2+2"}},
        )
        assert '"status":"ok"' in calc or '"status": "ok"' in calc, calc[-800:]

        print("AGENT-AUDIT PASS: agentd events in hash-chain, irreversible direct-call approval")
        guest.poweroff()
    finally:
        try:
            guest.close()
        except Exception:  # noqa: BLE001 - closing must not mask the failure
            pass
        for path in copies.values():
            try:
                os.unlink(path)
            except FileNotFoundError:
                pass


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"agent-audit: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
