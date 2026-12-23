#!/usr/bin/env python3
"""Agent Forge gate B: an agent creates an agent through approval + IPC.

Flow inside one guest boot:
  1. the assistant calls `agent.define` from chat; the tool stops on approval;
  2. the operator approves the exact draft (root console);
  3. harnessd compiles it against the assistant's capabilities, signs it with
     the OS-local T3 key, installs it and issues a spawn grant;
  4. the catalog shows origin=local, trust=T3, exposure=none;
  5. the assistant spawns the new agent with `agent.spawn` (grant, no cap);
  6. audit has agent.define and a root/child agent.spawn.

The bundled model is Qwen3-0.6B Q4_K_M under TCG, so every prompt is explicit
and retried a few times; the gate fails only when the tool never runs.

Run it through `make docker-agent-forge-test` (private image copies).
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

DEFINE_PROMPT = (
    'Call the agent.define tool exactly once with these arguments and do not change them: '
    '{"name":"chat-worker","goal":"Convert tab separated files in /work to spaces",'
    '"tools":["fs.read","fs.write"],"paths":["/work"],"lifecycle":"ephemeral","spawn":true}. '
    "Do not add any other field. Then answer DONE."
)
SPAWN_PROMPT = (
    'Call the agent.spawn tool exactly once with {"manifest":"chat-worker"}. '
    "Then answer DONE."
)


def main():
    copies = {}
    for name in ("models.img", "harnessos.img", "state.img"):
        source = os.path.join(OUT, name)
        if not os.path.exists(source):
            raise GuestError(f"missing artifact: {source}")
        copies[name] = tempfile.mktemp(prefix="harness-agent-forge-" + name + "-", suffix=".img")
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
        return out

    def health_ready(timeout=600):
        deadline = time.time() + timeout
        while time.time() < deadline:
            health = guest.run("harnessctl health", timeout=60)
            if "overall: ok" in health and "agentd" in health:
                return
            time.sleep(3)
        raise GuestError(f"LLM/agent not ready: {health[-800:]}")

    def approval_session(out):
        # The run emits the approval event itself; prefer it over the pending
        # file (the file is an implementation detail with an atomic rename).
        match = re.search(r'"session":\s*"(s-[0-9a-f]+)"', out)
        return match.group(1) if match else ""

    def dump_model_diagnostics(attempt, out):
        """Logs for a define attempt that never reached the approval gate.

        CI has no interactive access to the guest: without these tails a
        30-minute model step failure is indistinguishable between a slow
        prefill, a stuck gateway and an agent loop that never called the tool.
        """
        session = approval_session(out)
        print(
            f"agent_forge: attempt {attempt} session={session} out tail=\n{out[-1200:]}",
            file=sys.stderr,
        )
        for name, cmd in (
            ("llama-server.log", "tail -80 /var/log/harness/llama-server.log 2>/dev/null"),
            ("llmgw.log", "tail -40 /var/log/harness/llmgw.log 2>/dev/null"),
            ("a-assistant.log", "tail -80 /var/log/harness/a-assistant.log 2>/dev/null"),
        ):
            text = guest.run(cmd, timeout=30)
            print(f"agent_forge: attempt {attempt} {name} tail=\n{text[-2500:]}", file=sys.stderr)
        if session:
            transcript = guest.run(
                "tail -c 4000 "
                f"/var/lib/harness/agents/a-assistant/transcripts/{session}.jsonl 2>/dev/null",
                timeout=30,
            )
            print(
                f"agent_forge: attempt {attempt} transcript tail=\n{transcript[-2500:]}",
                file=sys.stderr,
            )

    def run_chat(prompt, timeout=1800):
        out = guest.run(
            f"harnessctl run --json '{prompt}' > /tmp/forge.out 2>&1; "
            "echo EXIT=$?; cat /tmp/forge.out",
            timeout=timeout,
        )
        match = re.search(r"EXIT=(\d+)", out)
        return (int(match.group(1)) if match else -1), out

    try:
        guest.wait_prompt(timeout=300)
        for _ in range(60):
            if "a-assistant" in guest.run("harnessctl agent list", timeout=30):
                break
            time.sleep(2)
        else:
            raise GuestError("assistant missing")
        health_ready()

        # Under TCG the 600s wall budget is too small for prompt+approval+spawn:
        # one model step takes minutes, and the assistant needs several steps
        # (tool proposal, after-approval answer, spawn) per attempt. Match the
        # scaled guest wait (GUEST_TIMEOUT_SCALE=3 x 1800s) so a slow but
        # working run is not cut in half by the budget check.
        #
        # Every prompt token is prefill time (~1.5 tok/s in TCG): with the
        # default `enabled = ["*"]` the router hands the model 16 tools
        # (2369 prompt tokens, ~30 min per model step). Each phase of the gate
        # needs exactly one tool, so the enabled list is trimmed to it.
        patched = run(
            "sed -i 's/^wall_ms = .*/wall_ms = 5400000/' /etc/harness.toml && "
            "sed -i '/^\\[tools\\]/,/^\\[/ s|^enabled = .*|enabled = "
            "[\"agent.define\"]|' /etc/harness.toml && "
            "grep '^wall_ms' /etc/harness.toml && grep '^enabled' /etc/harness.toml",
            timeout=30,
        )
        assert "wall_ms = 5400000" in patched, patched[-400:]
        assert 'enabled = ["agent.define"]' in patched, patched[-400:]
        pinned = run(
            "harnessctl agent pin a-assistant agent.define", timeout=120
        )
        assert "agent a-assistant: pinned" in pinned, pinned[-400:]
        restarted = run("harnessctl agent restart a-assistant", timeout=60)
        assert "agent restart" in restarted, restarted[-400:]
        for _ in range(60):
            ready = guest.run(
                "test -S /run/harness/agent.sock && echo SOCK_READY", timeout=30
            )
            if "SOCK_READY" in ready:
                break
            time.sleep(2)
        else:
            raise GuestError("assistant socket did not come back")

        # 1. The assistant asks to create an agent; the tool must stop for
        # approval. The model occasionally answers without calling the tool.
        session = ""
        out = ""
        for attempt in range(1, 4):
            for _ in range(60):
                sock = guest.run(
                    "test -S /run/harness/agent.sock && echo SOCK_READY", timeout=30
                )
                if "SOCK_READY" in sock:
                    break
                time.sleep(2)
            code, out = run_chat(DEFINE_PROMPT)
            print(f"agent_forge: define attempt {attempt}: exit={code}", file=sys.stderr)
            if code == 3:
                session = approval_session(out)
                if session and "agent.define" in out:
                    break
            else:
                dump_model_diagnostics(attempt, out)
            time.sleep(5)
        assert code == 3 and session, (
            f"agent.define never asked for approval: exit={code}\n{out[-1500:]}"
        )

        assert '"tool":"agent.define"' in out or "agent.define" in out, out[-800:]

        # 2. Approve exactly the draft the model sent.
        pid_before = guest.run("harnessctl status 2>&1 | grep -i 'pid' | head -1", timeout=30)
        approved = run(f"harnessctl approve {session} --yes 2>&1", timeout=1800)
        pid_after = guest.run("harnessctl status 2>&1 | grep -i 'pid' | head -1", timeout=30)
        print(f"agent_forge: pid before={pid_before.strip()} after={pid_after.strip()}", file=sys.stderr)
        print(f"agent_forge: approve output tail=\n{approved[-2000:]}", file=sys.stderr)
        assert "error" not in approved.lower(), approved[-1500:]

        # 3. Installed as a local T3 agent, invisible to the UI.
        catalog = ""
        for _ in range(30):
            catalog = run("harnessctl agent catalog", timeout=60)
            if "chat-worker" in catalog:
                break
            time.sleep(2)
        if "chat-worker" not in catalog:
            transcript = guest.run(
                "grep -E 'agent\\.define|tool error|agent tool' "
                f"/var/lib/harness/agents/a-assistant/transcripts/{session}.jsonl 2>/dev/null | tail -20",
                timeout=30,
            )
            audit = guest.run(
                "grep -c agent.define /var/lib/harness/audit.jsonl 2>/dev/null || true",
                timeout=30,
            )
            logs = guest.run(
                "tail -40 /var/log/harness/harnessd.log 2>/dev/null || true", timeout=30
            )
            panic = guest.run(
                "cat /var/lib/harness/harnessd.panic 2>/dev/null || echo no-panic-file",
                timeout=30,
            )
            raise GuestError(
                "agent.define did not install: catalog="
                + catalog[-400:]
                + "\ntranscript:\n"
                + transcript[-1500:]
                + "\naudit: "
                + audit[-200:]
                + "\npanic: "
                + panic[-800:]
                + "\nharnessd:\n"
                + logs[-1200:]
            )
        assert '"origin": "local"' in catalog, catalog[-1200:]
        assert '"trust": "T3"' in catalog, catalog[-1200:]
        assert '"exposure": "none"' in catalog, catalog[-1200:]
        assert '"spawnable"' not in catalog

        # 4. A spawn grant was issued for the exact digest.
        grants = run("harnessctl agent grants a-assistant", timeout=60)
        assert "chat-worker" in grants, grants[-800:]
        digest_match = re.search(r"sha256:[0-9a-f]{64}", grants)
        assert digest_match, grants[-800:]

        # 5. The assistant spawns it through the grant (the assistant has no
        # Spawn cap for this digest). Switch the model-facing tool list to
        # agent.spawn only and restart the assistant (config reload, no model
        # call): the model cannot fall into the approval-gated agent.define
        # again (that cost a whole extra 30-60 minute attempt in CI).
        respawn = run(
            "sed -i '/^\\[tools\\]/,/^\\[/ s|^enabled = .*|enabled = "
            "[\"agent.spawn\"]|' /etc/harness.toml && "
            "grep '^enabled' /etc/harness.toml && "
            "harnessctl agent pin a-assistant agent.spawn && "
            "harnessctl agent restart a-assistant",
            timeout=120,
        )
        assert 'enabled = ["agent.spawn"]' in respawn, respawn[-400:]
        assert "agent restart" in respawn, respawn[-400:]
        for _ in range(60):
            ready = guest.run(
                "test -S /run/harness/agent.sock && echo SOCK_READY", timeout=30
            )
            if "SOCK_READY" in ready:
                break
            time.sleep(2)
        else:
            raise GuestError("assistant socket did not come back before spawn")

        spawned = ""
        for attempt in range(1, 4):
            code, out = run_chat(SPAWN_PROMPT)
            print(f"agent_forge: spawn attempt {attempt}: exit={code}", file=sys.stderr)
            listed = run("harnessctl agent list", timeout=30)
            if re.search(r"a-worker-[a-z0-9]+", listed):
                spawned = listed
                break
            time.sleep(5)
        if not spawned:
            logs = guest.run(
                "grep -E 'forge:|ipc: spawn|ipc: agent.define' "
                "/var/log/harness/harnessd.log | tail -20",
                timeout=30,
            )
            raise GuestError(
                "agent.spawn did not run through the grant\n"
                + out[-1200:]
                + "\nharnessd forge log:\n"
                + logs[-1500:]
            )

        # 6. Audit: creation, definition and the child spawn.
        audit = run("grep -c agent.define /var/lib/harness/audit.jsonl", timeout=30)
        assert re.search(r"\b[1-9]\d*\b", audit), audit[-200:]
        audit = run("grep -c 'agent.spawn' /var/lib/harness/audit.jsonl", timeout=30)
        assert re.search(r"\b[1-9]\d*\b", audit), audit[-200:]

        # 7. UI surface: the tools endpoint marks agent.define as approval-gated
        # and the wizard markup ships.
        token = ""
        for _ in range(30):
            match = re.search(
                r"[0-9a-f]{64}",
                guest.run("cat /run/harness/ui.token 2>/dev/null", timeout=30),
            )
            if match:
                token = match.group(0)
                break
        assert token, "ui token missing"
        tools = run(
            f'wget -qO- "http://127.0.0.1:8090/api/agents/tools?token={token}"', timeout=60
        )
        assert "agent.define" in tools, tools[-800:]
        assert '"requires_approval":true' in tools, tools[-800:]
        page = run(
            f'wget -qO- "http://127.0.0.1:8090/?token={token}" 2>&1 || true',
            timeout=60,
        )
        script = run(
            f'wget -qO- "http://127.0.0.1:8090/app.js?token={token}" 2>&1 || true',
            timeout=60,
        )
        assert "agentCreateOpen" in page or "agentCreateForm" in page or "agentCreateOpen" in script, (
            page[-800:] + script[-400:]
        )

        print("agent_forge: PASS (define→approval→install→grant→spawn, audit, UI)")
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
        print(f"agent_forge: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
