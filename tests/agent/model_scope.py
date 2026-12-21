#!/usr/bin/env python3
"""Gate: agent default model and per-session model selection are independent."""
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

GOAL = "Convert XLSX tables in /work/in to CSV files in /work/out"


def parse_session(text):
    match = re.search(
        r"session:\s*(\S+)\s+agent:\s*(\S+)\s+model:\s*(\S+)\s+\(([^)]+)\)",
        text,
    )
    if not match:
        raise AssertionError("cannot parse session output: " + text[-800:])
    return match.group(1), match.group(2), match.group(3), match.group(4)


def main():
    copies = {}
    for name in ("models.img", "harnessos.img", "state.img"):
        source = os.path.join(OUT, name)
        if not os.path.exists(source):
            raise GuestError(f"missing artifact: {source}")
        copies[name] = tempfile.mktemp(prefix="harness-model-scope-" + name + "-", suffix=".img")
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

    def model_file(agent):
        out = run(f"cat /var/lib/harness/agent-model/{agent}", timeout=30)
        values = [
            line.strip()
            for line in out.splitlines()
            if re.fullmatch(r"[A-Za-z0-9._-]{1,64}", line.strip())
        ]
        assert values, out[-400:]
        return values[-1]

    try:
        guest.wait_prompt(timeout=300)
        for _ in range(120):
            health = guest.run("harnessctl health", timeout=60)
            socket = guest.run(
                "test -S /run/harness/agent.sock && echo agent-socket-ok", timeout=30
            )
            if "harnessd" in health and "agent-socket-ok" in socket:
                break
            time.sleep(3)
        else:
            raise GuestError(f"agent not ready: {health[-600:]}")

        # 0. System-app bootstrap materializes one default model in the passport.
        original = model_file("a-assistant")
        assert original, "preinstalled agent has no seeded default model"
        assert "\n" not in original
        audit = run("grep -c agent.model_default_seeded /var/lib/harness/audit.jsonl", timeout=30)
        assert re.search(r"\b[1-9]\d*\b", audit), audit[-200:]

        # Add a second installed profile with a dummy key; no model call is made.
        run("printf 'sk-gate\\n' > /tmp/gate.key", timeout=30)
        run(
            "harnessctl llm add-profile gate --protocol openai --provider Gate "
            "--base-url https://127.0.0.1:9/v1 --model gate-model "
            "--key-file /tmp/gate.key --egress",
            timeout=120,
        )

        # 1. New session copies the agent default.
        first = run("harnessctl session create --agent a-assistant", timeout=60)
        session1, agent, model, source = parse_session(first)
        assert agent == "a-assistant"
        assert model == original and source == "agent_default", first[-600:]

        # 2. Session choice is user-owned, persisted, and does not change the passport.
        run(f"harnessctl session model a-assistant {session1} gate", timeout=60)
        selected = run(f"harnessctl session get a-assistant {session1}", timeout=60)
        _, _, model, source = parse_session(selected)
        assert model == "gate" and source == "user", selected[-600:]
        assert model_file("a-assistant") == original, (
            "session selection leaked into the agent default"
        )
        mode = run(f"ls -l /var/lib/harness/session-model/a-assistant/{session1}", timeout=30)
        assert "-rw-------" in mode, mode[-400:]

        # 3. A new chat still starts from the passport, not the previous session.
        session2, _, model, source = parse_session(
            run("harnessctl session create --agent a-assistant", timeout=60)
        )
        assert model == original and source == "agent_default"
        run(f"harnessctl session model a-assistant {session2} local", timeout=60)

        # 4. Changing the agent default affects only new sessions.
        changed = run("harnessctl agent model a-assistant gate", timeout=60)
        assert "default model -> gate" in changed, changed[-600:]
        _, _, existing, source = parse_session(
            run(f"harnessctl session get a-assistant {session2}", timeout=60)
        )
        assert existing == "local" and source == "user", existing
        session3, _, model, source = parse_session(
            run("harnessctl session create --agent a-assistant", timeout=60)
        )
        assert model == "gate" and source == "agent_default"

        # 5. System model changes never rewrite configured agents/sessions.
        status = run("harnessctl llm status", timeout=60)
        active_match = re.search(r"active profile:\s*(\S+)", status)
        assert active_match, status[-600:]
        active = active_match.group(1)
        next_system = "local" if active != "local" else "gate"
        run(f"harnessctl llm use {next_system}", timeout=60)
        assert model_file("a-assistant") == "gate", (
            "system model switch overwrote the agent default"
        )
        session4, _, model, source = parse_session(
            run("harnessctl session create --agent a-assistant", timeout=60)
        )
        assert model == "gate" and source == "agent_default"

        # 6. A second agent keeps its own default; egress policy is enforced.
        run(
            'harnessctl agent new gate-worker --goal "' + GOAL + '" '
            "--tools fs.read --paths /work --exposure none --model local "
            "--out /work/gate-worker.json",
            timeout=60,
        )
        run("harnessctl agent create /work/gate-worker.json", timeout=120)
        worker_changed = run("harnessctl agent model a-gate-worker local", timeout=60)
        assert "default model -> local" in worker_changed, worker_changed[-600:]
        assert model_file("a-gate-worker") == "local"
        denied = guest.run(
            "harnessctl agent model a-gate-worker gate 2>&1 || true", timeout=60
        )
        assert "egress" in denied, denied[-600:]
        assert model_file("a-gate-worker") == "local", "another agent's default changed"
        assert model_file("a-assistant") == "gate"

        # 6b. Built-in app-manager stays controllable after its catalog copy is
        # missing and the agent is stopped (the registry may still show a
        # terminated instance). This is the UI settings case.
        guest.run("harnessctl agent stop a-app-manager 2>&1 || true", timeout=60)
        run("rm -f /var/lib/harness/manifests/a-app-manager.json", timeout=30)
        app_manager = run("harnessctl agent model a-app-manager gate", timeout=60)
        assert "default model -> gate" in app_manager, app_manager[-600:]
        assert model_file("a-app-manager") == "gate"
        token = re.search(r"[0-9a-f]{64}", run("cat /run/harness/ui.token", timeout=30))
        assert token, "ui token missing"
        status_excerpt = run(
            'wget -qO /tmp/model-scope-status.json '
            '"http://127.0.0.1:8090/api/status?token=' + token.group(0) + '"; '
            "grep -o '{\"agent\":\"a-app-manager\",\"allowed_profiles\":[^}]*}' "
            "/tmp/model-scope-status.json || true",
            timeout=60,
        )
        items = [
            line.strip()
            for line in status_excerpt.splitlines()
            if line.strip().startswith('{"agent":"a-app-manager"')
        ]
        assert items, status_excerpt[-800:]
        app_model = items[0]
        assert '"default_model":"gate"' in app_model, app_model
        assert '"gate"' in app_model and '"allowed_profiles"' in app_model, app_model

        # 7. A profile referenced by an agent/session cannot be removed silently.
        blocked = guest.run(
            "harnessctl llm remove-profile gate --purge-key 2>&1 || true", timeout=60
        )
        assert "referenced" in blocked, blocked[-600:]
        key_check = run("ls -l /var/lib/harness/llm/gate.key", timeout=30)
        assert "-rw-------" in key_check and "gate.key" in key_check, key_check[-400:]

        # 8. Audit chain records both scopes.
        for event in ("session.model_set", "agent.default_model_set"):
            count = run(f"grep -c {event} /var/lib/harness/audit.jsonl", timeout=30)
            assert re.search(r"\b[1-9]\d*\b", count), f"{event} missing: {count[-200:]}"
        chain = run("harnessctl logs --verify", timeout=60)
        assert "hash-chain OK" in chain, chain[-600:]

        print(
            "model_scope: PASS (session isolated, passport preserved, system change ignored, "
            "two agents independent, egress enforced)"
        )
        guest.poweroff()
    finally:
        guest.close()
        for path in copies.values():
            if os.path.exists(path):
                os.unlink(path)


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, ValueError) as error:
        traceback.print_exc()
        print(f"model_scope: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
