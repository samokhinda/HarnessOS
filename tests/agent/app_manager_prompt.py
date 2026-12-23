#!/usr/bin/env python3
"""E2E gate: the T2 app-manager creates an app from an explicit prompt.

Boots the image, switches the default chat agent to a-app-manager, asks it to
call app.verify and then agent.define with an A2UI draft, approves the exact
draft and checks the app appears with origin=local/T3 and has_ui=true.
Uses the bundled local model under TCG; the prompts are explicit and retried.
"""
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

VERIFY_PROMPT = (
    'Call the app.verify tool exactly once with {"id":"a-app-manager"} and then '
    "answer DONE."
)
DEFINE_PROMPT = (
    'Call the agent.define tool exactly once with these arguments and do not change them: '
    '{"name":"mgr-demo","goal":"Show a demo app surface for the operator",'
    '"tools":["fs.read","ui.update"],"paths":["/work"],"lifecycle":"persistent","spawn":true,'
    '"ui":{"protocol":"a2ui/1.0","catalog":"harnessos/basic/v1","messages":['
    '{"version":"1.0","createSurface":{"surfaceId":"main","catalogId":"harnessos/basic/v1"}}],'
    '"actions":{}}}. Then answer DONE.'
)


def main():
    copies = {}
    for name in ("models.img", "harnessos.img", "state.img"):
        source = os.path.join(OUT, name)
        if not os.path.exists(source):
            raise GuestError(f"missing artifact: {source}")
        copies[name] = tempfile.mktemp(prefix="harness-appmgr-prompt-" + name + "-", suffix=".img")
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
        return guest.run(cmd, timeout=timeout)

    def health_ready(timeout=600):
        deadline = time.time() + timeout
        while time.time() < deadline:
            health = run("harnessctl health", 60)
            if "overall: ok" in health and "agentd" in health:
                return
            time.sleep(3)
        raise GuestError(f"LLM/agent not ready: {health[-800:]}")

    def run_chat(prompt, timeout=1800):
        out = run(
            f"harnessctl run --json '{prompt}' > /tmp/mgr.out 2>&1; "
            "echo EXIT=$?; cat /tmp/mgr.out",
            timeout=timeout,
        )
        match = re.search(r"EXIT=(\d+)", out)
        return (int(match.group(1)) if match else -1), out

    can_create = False
    try:
        guest.wait_prompt(timeout=300)
        health_ready()
        # Keep the slow TCG model within the wall budget, then switch the
        # default chat agent to the built-in manager.
        run("sed -i 's/^wall_ms = .*/wall_ms = 1800000/' /etc/harness.toml", 30)
        run("harnessctl agent use a-app-manager", 120)
        for _ in range(60):
            sock = run("test -S /run/harness/agent.sock && echo SOCK_READY", 30)
            if "SOCK_READY" in sock:
                break
            time.sleep(2)
        else:
            raise GuestError("app-manager socket did not become ready")
        pinned = run(
            "harnessctl agent pin a-app-manager app.verify agent.define", 120
        )
        assert "agent a-app-manager: pinned" in pinned, pinned[-400:]
        for _ in range(60):
            sock = run("test -S /run/harness/agent.sock && echo SOCK_READY", 30)
            if "SOCK_READY" in sock:
                break
            time.sleep(2)
        else:
            raise GuestError("app-manager socket did not come back after pin")
        health_ready()

        # 1. Read-only catalog/verify tool through the manager's own token.
        code, out = -1, ""
        verify_marker = ""
        for attempt in range(1, 4):
            code, out = run_chat(VERIFY_PROMPT)
            print(f"app_manager_prompt: verify attempt {attempt}: exit={code}", file=sys.stderr)
            verify_marker = run(
                "grep -R -l 'app.verify' /var/lib/harness/agents/a-app-manager/transcripts/ 2>/dev/null | tail -1",
                30,
            )
            if code == 0 and verify_marker.strip():
                break
            time.sleep(5)
        assert code == 0, f"manager app.verify failed: exit={code}\n{out[-1500:]}"
        assert verify_marker.strip(), "app.verify was not recorded in the manager transcript"

        # 2. App creation through ManageApps + approval.
        session = ""
        code, out = -1, ""
        for attempt in range(1, 4):
            for _ in range(60):
                sock = run("test -S /run/harness/agent.sock && echo SOCK_READY", 30)
                if "SOCK_READY" in sock:
                    break
                time.sleep(2)
            code, out = run_chat(DEFINE_PROMPT)
            print(f"app_manager_prompt: define attempt {attempt}: exit={code}", file=sys.stderr)
            if code == 3:
                match = re.search(r'"session":\s*"(s-[0-9a-f]+)"', out)
                session = match.group(1) if match else ""
                if session and "agent.define" in out:
                    break
            time.sleep(5)
        assert code == 3 and session, f"manager agent.define never asked for approval: {out[-1500:]}"
        approved = run(f"harnessctl approve {session} --yes 2>&1", timeout=1800)
        print(f"app_manager_prompt: approve output tail={approved[-1500:]}", file=sys.stderr)
        assert "error" not in approved.lower(), approved[-1500:]

        catalog = ""
        for _ in range(30):
            catalog = run("harnessctl agent catalog", 60)
            if "mgr-demo" in catalog:
                break
            time.sleep(2)
        if "mgr-demo" not in catalog:
            transcript = run(
                f"tail -60 /var/lib/harness/agents/a-app-manager/transcripts/{session}.jsonl 2>/dev/null",
                30,
            )
            logs = run("tail -80 /var/log/harness/harnessd.log 2>/dev/null", 30)
            audit = run(
                r"grep -E 'agent.define|app\.|tool error' /var/lib/harness/audit.jsonl 2>/dev/null | tail -20",
                30,
            )
            raise GuestError(
                "manager did not install mgr-demo: catalog=" + catalog[-800:]
                + "\napprove=" + approved[-1200:]
                + "\ntranscript=" + transcript[-2000:]
                + "\naudit=" + audit[-1500:]
                + "\nlogs=" + logs[-2000:]
            )
        verified = run("harnessctl app verify a-mgr-demo", 60)
        assert '"has_ui": true' in verified, verified[-1500:]
        assert '"origin": "local"' in verified, verified[-1500:]
        assert '"trust": "T3"' in verified, verified[-1500:]
        can_create = True
        print("app_manager_prompt: PASS (manager app.verify + define app with UI via approval)")
        guest.poweroff()
    finally:
        guest.close()
        for path in copies.values():
            try:
                os.remove(path)
            except OSError:
                pass


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"app_manager_prompt: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
