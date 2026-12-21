#!/usr/bin/env python3
"""P1-A gate: root broker + unprivileged harnessui loopback status."""
import json
import os
import re
import shutil
import sys
import tempfile
import time
import traceback

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
OUT = os.environ.get("OUT_DIR", os.path.join(REPO, "image", "out"))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402


def main():
    model_copy = tempfile.mktemp(prefix="harness-ui-models-", suffix=".img")
    disk_copy = tempfile.mktemp(prefix="harness-ui-disk-", suffix=".img")
    state_copy = tempfile.mktemp(prefix="harness-ui-state-", suffix=".img")
    source = os.path.join(OUT, "models.img")
    if os.path.exists(source):
        shutil.copyfile(source, model_copy)
    for source, target in [
        (os.path.join(OUT, "harnessos.img"), disk_copy),
        (os.path.join(OUT, "state.img"), state_copy),
    ]:
        if os.path.exists(source):
            shutil.copyfile(source, target)
    guest = Guest(
        slot="a",
        boot_timeout=300,
        env={
            "HARNESSOS_MODEL_IMG": model_copy,
            "HARNESSOS_DISK": disk_copy,
            "HARNESSOS_STATE_IMG": state_copy,
        },
    )
    try:
        guest.wait_prompt(timeout=300)
        for _ in range(60):
            if "a-assistant" in guest.run("harnessctl agent list", timeout=30):
                break
            time.sleep(2)
        else:
            raise GuestError("assistant missing")

        pid = ""
        for _ in range(120):
            token_out = guest.run("cat /run/harness/ui.token 2>/dev/null", timeout=30)
            listing = guest.run("ps | grep 'harnessui --listen' | grep -v grep", timeout=30)
            match = re.search(r"\b(\d+)\b", listing)
            if match and re.search(r"[0-9a-f]{64}", token_out):
                pid = match.group(1)
                break
            time.sleep(2)
        else:
            raise GuestError("harnessui did not auto-start")
        uid = guest.run(f"cat /proc/{pid}/status | grep '^Uid:'", timeout=30)
        assert "60043" in uid, (
            uid[-500:]
            + "\nPS:\n"
            + guest.run("ps | grep harnessui | grep -v grep", timeout=30)[-1200:]
            + "\nLOG:\n"
            + guest.run("cat /var/log/harness/harnessui.log 2>/dev/null", timeout=30)[-1200:]
        )

        token_output = guest.run("cat /run/harness/ui.token", timeout=30)
        match = re.search(r"[0-9a-f]{64}", token_output)
        assert match, token_output[-800:]
        token = match.group(0)
        for _ in range(30):
            body = guest.run(
                f'wget -qO- "http://127.0.0.1:8090/api/status?token={token}"',
                timeout=60,
            )
            if '"harness"' in body and '"default_agent"' in body:
                break
            time.sleep(1)
        else:
            raise GuestError(f"status failed: {body[-1200:]}")
        assert '"profiles"' in body or '"models"' in body, body[-1200:]
        # Only installed profiles are listed, each with the user-facing label.
        assert (
            '"provider":"DeepSeek"' in body
            or '"provider":"Local (llama.cpp)"' in body
        ), body[-1200:]
        for legacy in ("qwen", "zai", "kimi", "cloud-openai", "custom"):
            assert f'"name":"{legacy}"' not in body, body[-1200:]
        # The effective model must come from harnessd's resolver, not from the
        # manifest pin guessed on the client.
        assert '"model_resolution"' in body, body[-1200:]
        assert '"source":"agent_default"' in body or '"source":"agent"' in body \
            or '"source":"manifest"' in body, body[-1200:]
        trace_body = guest.run(
            f'wget -qO- "http://127.0.0.1:8090/api/trace?token={token}"',
            timeout=60,
        )
        assert '"spans"' in trace_body, trace_body[-1200:]
        html_path = "/tmp/harness-ui-p1.html"
        guest.run(
            f'wget -qO {html_path} --header="Cookie: harnessui_token={token}" '
            '"http://127.0.0.1:8090/"',
            timeout=60,
        )

        def has_marker(marker):
            out = guest.run(f"grep -c '{marker}' {html_path}", timeout=30)
            # guest.run echoes the command line, so only parse standalone
            # numeric lines produced by grep -c.
            for line in out.splitlines():
                line = line.strip()
                if line.isdigit():
                    return int(line) > 0
            return False

        # Do not dump the whole page over the serial console: with a large
        # index the capture can lose the beginning and produce false negatives.
        assert has_marker("Mission Control"), "index page missing brand"
        assert not has_marker("const TOKEN"), "index must not embed the UI token"
        # P0 chat: thread log, composer controls and approval slot.
        for marker in ('id="thread"', 'id="chatStatus"', 'id="newChat"', 'id="stop"'):
            assert has_marker(marker), f"chat UI missing {marker}"
        # Narrow layout: the rail is a drawer behind a toggle, not a stack.
        assert has_marker('id="navToggle"'), "navigation toggle missing"
        assert has_marker('id="navOverlay"'), "navigation overlay missing"
        # Static assets are embedded in the binary and served behind the cookie.
        css = guest.run(
            f'wget -qO- --header="Cookie: harnessui_token={token}" '
            '"http://127.0.0.1:8090/styles.css"',
            timeout=60,
        )
        assert "--bg" in css, css[-800:]
        guest.run(
            f'wget -qO /tmp/harness-app.js --header="Cookie: harnessui_token={token}" '
            '"http://127.0.0.1:8090/app.js"',
            timeout=60,
        )
        js_hit = guest.run(
            "grep -c chatState /tmp/harness-app.js || true", timeout=30
        )
        assert re.search(r"\b[1-9]\d*\b", js_hit), "app.js did not contain chatState: " + js_hit[-400:]
        def audit_count(kind):
            """Count audit entries of a kind; the shipped state may already hold some."""
            out = guest.run(
                f"grep -c {kind} /var/lib/harness/audit.jsonl || true", timeout=30
            )
            match = re.search(r"\b(\d+)\b", out)
            return int(match.group(1)) if match else 0

        base_model_use = audit_count("ui.model_use")
        base_restart = audit_count("ui.agent_restart")
        # Mutating endpoint: CSRF header, profile validation, real switch.
        # busybox wget prints the status line (not the body) on 4xx, which is
        # enough to prove the rejection.
        no_header = guest.run(
            "wget -qO- --header='Content-Type: application/json' "
            "--post-data='{\"profile\":\"local\"}' "
            f"'http://127.0.0.1:8090/api/models/active?token={token}' 2>&1 || true",
            timeout=60,
        )
        assert "HTTP/1.1 400" in no_header, no_header[-800:]
        unknown = guest.run(
            "wget -qO- --header='Content-Type: application/json' "
            "--header='X-Harness-UI-Action: 1' "
            "--post-data='{\"profile\":\"nope\"}' "
            f"'http://127.0.0.1:8090/api/models/active?token={token}' 2>&1 || true",
            timeout=60,
        )
        assert "HTTP/1.1 400" in unknown, unknown[-800:]
        switched = guest.run(
            "wget -qO- --header='Content-Type: application/json' "
            "--header='X-Harness-UI-Action: 1' "
            "--post-data='{\"profile\":\"local\"}' "
            f"'http://127.0.0.1:8090/api/models/active?token={token}'",
            timeout=120,
        )
        assert '"active":"local"' in switched, switched[-800:]
        assert audit_count("ui.model_use") == base_model_use + 1, (
            "ui.model_use was not appended to the audit chain"
        )
        chain = guest.run("harnessctl logs --verify", timeout=60)
        assert "hash-chain OK" in chain, chain[-600:]
        # Mutating action without the CSRF-style header is refused.
        restart_no_header = guest.run(
            "wget -qO- --header='Content-Type: application/json' "
            "--post-data='{\"id\":\"a-assistant\"}' "
            f"'http://127.0.0.1:8090/api/agents/restart?token={token}' 2>&1",
            timeout=60,
        )
        assert "HTTP/1.1 400" in restart_no_header, restart_no_header[-800:]
        restart_bad_id = guest.run(
            "wget -qO- --header='Content-Type: application/json' "
            "--header='X-Harness-UI-Action: 1' "
            "--post-data='{\"id\":\"../escape\"}' "
            f"'http://127.0.0.1:8090/api/agents/restart?token={token}' 2>&1",
            timeout=60,
        )
        assert "HTTP/1.1 400" in restart_bad_id, restart_bad_id[-800:]
        restarted = guest.run(
            "wget -qO- --header='Content-Type: application/json' "
            "--header='X-Harness-UI-Action: 1' "
            "--post-data='{\"id\":\"a-assistant\"}' "
            f"'http://127.0.0.1:8090/api/agents/restart?token={token}'",
            timeout=180,
        )
        assert '"ok":true' in restarted, restarted[-800:]
        # The restarted agent comes back and re-reads the system model profile.
        state_after = ""
        for _ in range(30):
            state_after = guest.run(
                f'wget -qO- "http://127.0.0.1:8090/api/status?token={token}"',
                timeout=60,
            )
            if '"state":"running"' in state_after:
                break
            time.sleep(2)
        assert '"state":"running"' in state_after, (
            "agent did not come back after restart: " + state_after[-1200:]
        )
        assert '"id":"a-assistant"' in state_after, state_after[-1200:]
        assert audit_count("ui.agent_restart") == base_restart + 1, (
            "ui.agent_restart was not appended to the audit chain"
        )
        chain_after = guest.run("harnessctl logs --verify", timeout=60)
        assert "hash-chain OK" in chain_after, chain_after[-600:]
        sse = guest.run(
            f"printf 'GET /api/events HTTP/1.0\\r\\nCookie: harnessui_token={token}\\r\\n\\r\\n' "
            "| nc 127.0.0.1 8090 | head -12",
            timeout=30,
        )
        assert "event: status" in sse, sse[-1200:]
        agui = guest.run(
            "wget -qO- --header='Content-Type: application/json' "
            "--post-data='{\"message\":\"Reply with OK\"}' "
            f"'http://127.0.0.1:8090/api/agui?token={token}'",
            timeout=900,
        )
        assert "RUN_STARTED" in agui, agui[-1600:]
        assert "RUN_FINISHED" in agui or "RUN_ERROR" in agui, agui[-1600:]
        # The UI must not invent session ids: the first run reports the real
        # session and the next message may continue it.
        started = re.search(r'"threadId":"([^"]+)"', agui)
        assert started, agui[-1600:]
        session = started.group(1)
        assert session != "new" and re.fullmatch(r"s-[0-9a-z]+", session), (
            "agent did not report a real session: " + agui[-1600:]
        )
        follow = guest.run(
            "wget -qO- --header='Content-Type: application/json' "
            f"--post-data='{{\"message\":\"Reply with OK\",\"session\":\"{session}\"}}' "
            f"'http://127.0.0.1:8090/api/agui?token={token}'",
            timeout=900,
        )
        assert f'"threadId":"{session}"' in follow, follow[-1600:]
        assert "RUN_FINISHED" in follow or "RUN_ERROR" in follow, follow[-1600:]
        run_match = re.search(r'"runId":"([^"]+)"', agui)
        assert run_match, agui[-1600:]
        replay = guest.run(
            f'wget -qO- "http://127.0.0.1:8090/api/agui/events?run={run_match.group(1)}'
            f'&last_event_id=1&token={token}"',
            timeout=60,
        )
        assert "RUN_FINISHED" in replay or "RUN_ERROR" in replay, replay[-1600:]
        # Chat history: the broker lists the agent's transcripts and returns
        # the events of one session; ids are validated before touching disk.
        sessions = guest.run(
            f'wget -qO- "http://127.0.0.1:8090/api/sessions?id=a-assistant&token={token}"',
            timeout=60,
        )
        assert session in sessions, sessions[-1600:]
        assert '"preview":"' in sessions, sessions[-1600:]
        history_path = "/tmp/harness-ui-p1-history.jsonl"
        guest.run(
            f'wget -qO {history_path} "http://127.0.0.1:8090/api/sessions/events'
            f'?id=a-assistant&session={session}&token={token}"',
            timeout=60,
        )

        def history_has(marker):
            out = guest.run(f"grep -c '{marker}' {history_path}", timeout=30)
            for line in out.splitlines():
                line = line.strip()
                if line.isdigit():
                    return int(line) > 0
            return False

        # The transcript can be large (model.request carries the system
        # prompt); inspect it inside the guest instead of flooding serial.
        assert history_has("user.message"), "history missing user.message"
        assert history_has("Reply with OK"), "history missing user content"
        bad_session = guest.run(
            f'wget -qO- "http://127.0.0.1:8090/api/sessions/events'
            f'?id=a-assistant&session=../audit&token={token}" 2>&1',
            timeout=60,
        )
        assert (
            "invalid session id" in bad_session or "HTTP/1.1 502" in bad_session
        ), bad_session[-900:]
        # Trace panel: spans of the run, the tree structure the UI needs, and
        # no prompt text or tool arguments leaving the OS.
        trace = guest.run(
            f'wget -qO- "http://127.0.0.1:8090/api/trace?limit=200&token={token}"',
            timeout=60,
        )
        assert '"trace_id"' in trace, trace[-1200:]
        assert '"parent_span_id"' in trace, trace[-1200:]
        assert '"duration_ns"' in trace, trace[-1200:]
        assert '"available"' in trace, trace[-1200:]
        assert "chat " in trace or "agent.step" in trace, trace[-1200:]
        assert "You are HarnessOS" not in trace, "prompt leaked into traces"
        assert '"harness.tool.args"' not in trace, "tool arguments leaked"
        agent_trace = guest.run(
            f'wget -qO- "http://127.0.0.1:8090/api/trace?agent=a-assistant&token={token}"',
            timeout=60,
        )
        assert "a-worker" not in agent_trace, agent_trace[-1200:]
        capped = guest.run(
            f'wget -qO- "http://127.0.0.1:8090/api/trace?limit=1&token={token}"',
            timeout=60,
        )
        assert '"truncated":true' in capped, capped[-900:]
        # Administration, read-only: logs, audit chain and harness.toml.
        logs = guest.run(
            f'wget -qO- "http://127.0.0.1:8090/api/logs?token={token}"',
            timeout=60,
        )
        assert "harnessd.log" in logs, logs[-1200:]
        assert '"bytes"' in logs, logs[-1200:]
        tail = guest.run(
            f'wget -qO- "http://127.0.0.1:8090/api/logs/tail'
            f'?name=harnessd.log&lines=20&token={token}"',
            timeout=60,
        )
        assert '"name":"harnessd.log"' in tail, tail[-1200:]
        assert '"lines"' in tail, tail[-1200:]
        bad_log = guest.run(
            f'wget -qO- "http://127.0.0.1:8090/api/logs/tail'
            f'?name=../audit.jsonl&token={token}" 2>&1',
            timeout=60,
        )
        assert (
            "invalid log name" in bad_log or "HTTP/1.1 502" in bad_log
        ), bad_log[-900:]
        audit = guest.run(
            f'wget -qO- "http://127.0.0.1:8090/api/audit?lines=200&token={token}"',
            timeout=60,
        )
        assert '"ok":true' in audit, audit[-1200:]
        assert "ui.model_use" in audit or "agent.spawn" in audit, audit[-1200:]
        config = guest.run(
            f'wget -qO- "http://127.0.0.1:8090/api/config?token={token}"',
            timeout=60,
        )
        assert '"autonomy"' in config, config[-1200:]
        assert '"allow_net"' in config, config[-1200:]
        assert '"tools_enabled"' in config, config[-1200:]
        # Package catalog: read-only listing plus the guarded write paths. No
        # arbitrary paths: only a plain `.oci` name from the fixed directory.
        catalog = guest.run(
            f'wget -qO- "http://127.0.0.1:8090/api/catalog?token={token}"',
            timeout=60,
        )
        assert '"installed"' in catalog, catalog[-1200:]
        assert '"packages"' in catalog, catalog[-1200:]
        assert '"package_dir":"/var/lib/harness/packages"' in catalog, catalog[-1200:]
        install_no_header = guest.run(
            "wget -qO- --header='Content-Type: application/json' "
            "--post-data='{\"name\":\"demo.oci\"}' "
            f"'http://127.0.0.1:8090/api/catalog/install?token={token}' 2>&1",
            timeout=60,
        )
        assert "HTTP/1.1 400" in install_no_header, install_no_header[-800:]
        install_traversal = guest.run(
            "wget -qO- --header='Content-Type: application/json' "
            "--header='X-Harness-UI-Action: 1' "
            "--post-data='{\"name\":\"../../etc/shadow.oci\"}' "
            f"'http://127.0.0.1:8090/api/catalog/install?token={token}' 2>&1",
            timeout=60,
        )
        assert (
            "invalid package name" in install_traversal
            or "HTTP/1.1 502" in install_traversal
        ), install_traversal[-900:]
        install_missing = guest.run(
            "wget -qO- --header='Content-Type: application/json' "
            "--header='X-Harness-UI-Action: 1' "
            "--post-data='{\"name\":\"demo.oci\"}' "
            f"'http://127.0.0.1:8090/api/catalog/install?token={token}' 2>&1",
            timeout=120,
        )
        assert (
            "is not in /var/lib/harness/packages" in install_missing
            or "HTTP/1.1 502" in install_missing
        ), install_missing[-900:]
        rollback_traversal = guest.run(
            "wget -qO- --header='Content-Type: application/json' "
            "--header='X-Harness-UI-Action: 1' "
            "--post-data='{\"id\":\"../etc\"}' "
            f"'http://127.0.0.1:8090/api/catalog/rollback?token={token}' 2>&1",
            timeout=60,
        )
        assert (
            "invalid agent id" in rollback_traversal
            or "HTTP/1.1 502" in rollback_traversal
        ), rollback_traversal[-900:]
        # Direct tool call: enabled tools run, approval-gated ones are refused
        # (the UI has no approver), bad shapes are rejected up front.
        tool_no_header = guest.run(
            "wget -qO- --header='Content-Type: application/json' "
            "--post-data='{\"session\":\"ui-p1\",\"tool\":\"calc\",\"arguments\":{\"expression\":\"6*7\"}}' "
            f"'http://127.0.0.1:8090/api/tool/call?token={token}' 2>&1",
            timeout=60,
        )
        assert "HTTP/1.1 400" in tool_no_header, tool_no_header[-800:]
        tool_ok = guest.run(
            "wget -qO- --header='Content-Type: application/json' "
            "--header='X-Harness-UI-Action: 1' "
            "--post-data='{\"session\":\"ui-p1\",\"tool\":\"calc\",\"arguments\":{\"expression\":\"6*7\"}}' "
            f"'http://127.0.0.1:8090/api/tool/call?token={token}'",
            timeout=120,
        )
        assert '"status":"ok"' in tool_ok, tool_ok[-1200:]
        assert "42" in tool_ok, tool_ok[-1200:]
        tool_gated = guest.run(
            "wget -qO- --header='Content-Type: application/json' "
            "--header='X-Harness-UI-Action: 1' "
            "--post-data='{\"session\":\"ui-p1\",\"tool\":\"fs.write\",\"arguments\":{\"path\":\"/work/x\",\"content\":\"y\"}}' "
            f"'http://127.0.0.1:8090/api/tool/call?token={token}'",
            timeout=120,
        )
        assert '"status":"approval_required"' in tool_gated, tool_gated[-1200:]
        tool_bad_name = guest.run(
            "wget -qO- --header='Content-Type: application/json' "
            "--header='X-Harness-UI-Action: 1' "
            "--post-data='{\"session\":\"ui-p1\",\"tool\":\"../shell\",\"arguments\":{}}' "
            f"'http://127.0.0.1:8090/api/tool/call?token={token}' 2>&1",
            timeout=60,
        )
        assert (
            "invalid tool name" in tool_bad_name or "HTTP/1.1 502" in tool_bad_name
        ), tool_bad_name[-900:]
        tool_audit = audit_count("ui.tool_call")
        assert tool_audit >= 2, "direct tool calls must be audited"
        print(
            "ui_p1: PASS (broker, uid 60043, cookie, /api/status, /, SSE, AG-UI, "
            "replay, sessions, traces, logs, audit, config, catalog, tool)"
        )
        guest.poweroff()
    finally:
        guest.close()
        for path in (model_copy, disk_copy, state_copy):
            if os.path.exists(path):
                os.unlink(path)


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, ValueError) as error:
        traceback.print_exc()
        print(f"ui_p1: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
