#!/usr/bin/env python3
"""Agent Forge gate A: create/install/spawn/promote a local agent from the CLI.

Flow inside one guest boot (no model generation, deterministic):
  1. the image ships the manifest template and the harnessos-agents skill;
  2. `harnessctl agent new` writes a draft, `validate` computes the digest;
  3. `agent create` signs it with the OS-local T3 key and installs it;
  4. `agent catalog` reports origin=local, trust=T3, exposure=none;
  5. `agent spawn` starts it top-level (no parent) and its socket appears;
  6. `agent promote --exposure user` + `agent use` makes it the default;
  7. tampering with the catalog file invalidates the signature and the
     manifest disappears from the catalog;
  8. audit contains agent.create / agent.promote / agent.spawn and the local
     key file is 0600.

Run it through `make docker-agent-cli-test` (private image copies).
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

GOAL = "Convert XLSX tables in /work/in to CSV files in /work/out"


def main():
    copies = {}
    for name in ("models.img", "harnessos.img", "state.img"):
        source = os.path.join(OUT, name)
        if not os.path.exists(source):
            raise GuestError(f"missing artifact: {source}")
        copies[name] = tempfile.mktemp(prefix="harness-agent-cli-" + name + "-", suffix=".img")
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
            socket = guest.run(
                "test -S /run/harness/agent.sock && echo agent-socket-ok", timeout=30
            )
            if "agentd" in health and "agent-socket-ok" in socket:
                break
            time.sleep(3)
        else:
            raise GuestError(f"agent/tool not ready: {health[-600:]}")

        # 1. Template and skill are part of the image.
        template = run("cat /usr/share/harness/templates/agent.v2.json", timeout=30)
        assert '"apiVersion": "harness/v2"' in template, template[:400]
        skill = run("cat /usr/share/harness/skills/harnessos-agents/SKILL.md", timeout=30)
        assert "agent.define" in skill and "agent create" in skill, skill[:600]

        # 2. Draft + validation.
        run(
            'harnessctl agent new gate-worker --goal "' + GOAL + '" '
            "--tools fs.read,fs.write,glob,grep --paths /work "
            "--exposure none --out /work/gate-worker.json",
            timeout=60,
        )
        validated = run("harnessctl agent validate /work/gate-worker.json", timeout=60)
        assert "digest    sha256:" in validated, validated[-800:]
        assert "not admissible yet" in validated, validated[-800:]

        # 3. Local T3 install.
        created = run("harnessctl agent create /work/gate-worker.json", timeout=120)
        assert "agent created: a-gate-worker" in created, created[-800:]
        digest = re.search(r"sha256:[0-9a-f]{64}", created)
        assert digest, created[-800:]

        # The OS-local signing key must never be world readable.
        key = guest.run("ls -l /var/lib/harness/trust/agent-local.key", timeout=30)
        assert "-rw-------" in key, key[-400:]

        catalog = run("harnessctl agent catalog", timeout=60)
        assert "gate-worker" in catalog, catalog[-800:]
        assert '"origin": "local"' in catalog, catalog[-800:]
        assert '"trust": "T3"' in catalog, catalog[-800:]
        assert '"exposure": "none"' in catalog, catalog[-800:]

        # 4. Top-level spawn: no parent, stable id, socket exists.
        spawned = run("harnessctl agent spawn gate-worker", timeout=180)
        assert "agent spawned: a-gate-worker" in spawned, spawned[-600:]
        for _ in range(60):
            sock = guest.run(
                "test -S /run/harness/agents/a-gate-worker.sock && echo sock-ok", timeout=30
            )
            if "sock-ok" in sock:
                break
            time.sleep(2)
        else:
            raise GuestError("spawned agent socket missing")
        listed = run("harnessctl agent list", timeout=30)
        assert "a-gate-worker" in listed, listed[-800:]
        # A top-level agent is not a child of the assistant.
        assert "a-worker-" not in listed, listed[-800:]

        # A second spawn of a running agent is refused, not duplicated.
        again = guest.run("harnessctl agent spawn gate-worker 2>&1", timeout=60)
        assert "already running" in again, again[-600:]

        # 5. Promote to the user-facing default and switch the chat agent.
        promoted = run("harnessctl agent promote a-gate-worker --exposure user", timeout=120)
        assert "exposure=user" in promoted, promoted[-600:]
        used = run("harnessctl agent use a-gate-worker", timeout=180)
        assert "default agent: a-gate-worker" in used, used[-600:]
        # The chat UI talks to the compat socket, so it must be repointed.
        link = guest.run("ls -l /run/harness/agent.sock", timeout=30)
        assert "a-gate-worker.sock" in link, link[-400:]
        catalog = run("harnessctl agent catalog", timeout=60)
        assert '"default": true' in catalog, catalog[-800:]

        # 6. Tampering with the catalog file breaks the signature.
        run(
            "sed -i 's/Convert XLSX tables/Gate tampered manifest/' "
            "/var/lib/harness/manifests/a-gate-worker.json",
            timeout=30,
        )
        catalog = run("harnessctl agent catalog", timeout=60)
        assert "gate-worker" not in catalog, (
            "tampered manifest must not be admitted: " + catalog[-800:]
        )

        # 7. Audit trail.
        audit = run("grep -c agent.create /var/lib/harness/audit.jsonl", timeout=30)
        assert re.search(r"\b[1-9]\d*\b", audit), audit[-200:]
        for event in ("agent.promote", "agent.spawn"):
            count = run(f"grep -c {event} /var/lib/harness/audit.jsonl", timeout=30)
            assert re.search(r"\b[1-9]\d*\b", count), f"{event} missing: {count[-200:]}"

        # 8. An empty tool list means no tools, not the global harness.toml set.
        run(
            'harnessctl agent new empty-worker --goal "Idle agent with no tools at all" '
            '--tools "" --paths /work --exposure none --out /work/empty-worker.json',
            timeout=60,
        )
        run("harnessctl agent create /work/empty-worker.json", timeout=120)
        inspect = run("harnessctl agent inspect a-empty-worker 2>&1 || true", timeout=30)
        # The agent is not running yet; inspect is expected to fail. Parse the
        # catalog instead: the manifest must have no tool capabilities.
        manifest = run("cat /var/lib/harness/manifests/a-empty-worker.json", timeout=30)
        assert '"type": "tool"' not in manifest, manifest[-800:]

        # 9. A cloud profile derives egress=allowlist/secret_scope=llm, so the
        # manifest pin can never point at a provider while claiming no egress.
        run(
            'harnessctl agent new cloud-worker --goal "Summarise files with the cloud model" '
            "--tools fs.read --paths /work --model deepseek --out /work/cloud-worker.json",
            timeout=60,
        )
        run("harnessctl agent create /work/cloud-worker.json", timeout=120)
        cloud = run("cat /var/lib/harness/manifests/a-cloud-worker.json", timeout=30)
        assert '"profile": "deepseek"' in cloud, cloud[-800:]
        assert '"egress": "allowlist"' in cloud, cloud[-800:]
        assert '"secret_scope": "llm"' in cloud, cloud[-800:]

        print("agent_cli: PASS (template, create, spawn, promote, tamper, audit, empty tools, cloud egress)")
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
        print(f"agent_cli: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
