#!/usr/bin/env python3
"""Gate: session grants ("Разрешить для сессии", docs/PLAN-APPROVAL-GRANTS.md).

Flow inside one guest boot:
  1. a chat task that needs `fs.write` stops for approval (exit 3);
  2. `harnessctl approve <session> --for-session --yes` approves and stores a
     grant;
  3. the next `fs.write` in the same session runs without stopping and the file
     appears in /work;
  4. while the grant is active a write outside /work is still denied (the grant
     never bypasses policy/sandbox);
  5. `harnessctl grants` lists the grant, `grants revoke` removes it, and the
     following write stops for approval again;
  6. audit holds approval.grant, approval.auto_granted and approval.revoke;
  7. UI surface: /api/grants answers and app.js ships the session button.

Run it through /tmp/harness-gate.sh (private image copies).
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

PROMPTS = [
    "Use the fs.write tool to create /work/{name} with the content {word}. "
    "Call the tool now; do not answer with prose or a tools array.",
    "Create /work/{name} containing {word}. You must call the fs.write tool, "
    "not describe it.",
]


def main():
    copies = {}
    for name in ("models.img", "harnessos.img", "state.img"):
        source = os.path.join(OUT, name)
        if not os.path.exists(source):
            raise GuestError(f"missing artifact: {source}")
        copies[name] = tempfile.mktemp(prefix="harness-grants-" + name + "-", suffix=".img")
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

    def ensure_agent(timeout=120):
        """harnessd may restart agentd (backoff); wait for the compat socket."""
        deadline = time.time() + timeout
        while time.time() < deadline:
            out = guest.run(
                "test -S /run/harness/agent.sock && echo agent-socket-ok", timeout=30
            )
            if "agent-socket-ok" in out:
                return
            time.sleep(2)
        raise GuestError("agent socket missing")

    def run_task(prompt, session=None, timeout=900):
        """One `harnessctl run --json`; returns (exit_code, output)."""
        session_arg = f"--session-id {session} " if session else ""
        code, out = -1, ""
        for _ in range(3):
            ensure_agent()
            escaped = (
                prompt.replace("\\", "\\\\")
                .replace('"', '\\"')
                .replace("$", "\\$")
                .replace("`", "\\`")
            )
            out = guest.run(
                f'harnessctl run --json {session_arg}"{escaped}" > /tmp/ag.out 2>&1; '
                "echo EXIT=$?; cat /tmp/ag.out",
                timeout=timeout,
            )
            match = re.search(r"EXIT=(\d+)", out)
            code = int(match.group(1)) if match else -1
            if code != 2:
                break
            time.sleep(3)
        return code, out

    def pending_session():
        """Session id of the pending approval.

        Prefer the RPC listing (works even if agentd rewrites the on-disk
        pending file); fall back to the persisted JSON for older builds.
        """
        listed = guest.run("harnessctl approvals 2>&1", timeout=60)
        match = re.search(r"session:\s*(s-[a-z0-9]+)", listed)
        if match:
            return match.group(1)
        raw = guest.run(
            "cat /var/lib/harness/agents/a-assistant/sessions.pending.json 2>/dev/null || true",
            timeout=30,
        )
        match = re.search(r'"(s-[a-z0-9]+)"\s*:', raw)
        return match.group(1) if match else ""

    def file_exists(path):
        return "No such file" not in run(f"ls -l {path} 2>&1 || true", timeout=30)

    def transcript_count(kind, session):
        """Occurrences of an event type in the session transcript.

        agentd runs with its own audit log disabled (harnessd owns the hash
        chain), so grant events are observed in the transcript.
        """
        out = guest.run(
            "grep -c " + kind
            + " /var/lib/harness/agents/a-assistant/transcripts/" + session + ".jsonl"
            " 2>/dev/null || true",
            timeout=30,
        )
        match = re.search(r"\b(\d+)\b", out)
        return int(match.group(1)) if match else 0

    try:
        guest.wait_prompt(timeout=300)
        # agentd and toold come up behind the prompt; wait before the first run.
        for _ in range(100):
            health = guest.run("harnessctl health", timeout=120)
            socket = guest.run(
                "test -S /run/harness/agent.sock && echo agent-socket-ok", timeout=30
            )
            if "overall: ok" in health and "agent-socket-ok" in socket:
                break
            time.sleep(3)
        else:
            raise GuestError(f"agent/tool not ready: {health[-600:]}")
        # Stop a grant left over from an earlier manual run in the shared state.
        guest.run("rm -f /var/lib/harness/agents/a-assistant/sessions.grants.json", timeout=30)
        guest.run("rm -f /work/grant_a.txt /work/grant_b.txt", timeout=30)
        pinned = guest.run(
            "harnessctl agent pin a-assistant fs.write fs.read", timeout=120
        )
        assert "agent a-assistant: pinned" in pinned, pinned[-400:]

        # 1. First write needs approval. The session id comes from the pending
        # file: `run --session-id` only accepts an existing session.
        out = ""
        code = -1
        for template in PROMPTS:
            code, out = run_task(template.format(name="grant_a.txt", word="one"))
            if code == 3:
                break
        assert code == 3, f"expected approval (exit 3), got {code}: {out[-1500:]}"
        assert (
            "approval_required" in out or "approval required" in out
        ), out[-1500:]
        session = pending_session()
        assert session, "pending approval has no session id"

        # 2. Approve for the session.
        approved = run(f"harnessctl approve {session} --for-session --yes 2>&1", timeout=120)
        assert "error" not in approved.lower(), approved[-1500:]
        listed = run("harnessctl grants", timeout=60)
        assert "fs.write" in listed, listed[-800:]

        # 3. Second write runs without stopping and lands in /work.
        code, out = run_task(PROMPTS[0].format(name="grant_b.txt", word="two"), session)
        assert code == 0, f"grant must skip approval, got {code}: {out[-1500:]}"
        assert file_exists("/work/grant_b.txt"), f"fs.write did not run: {out[-1500:]}"

        # 3b. Read-then-overwrite must pass the observation policy. Regression:
        # toold never recorded fs.read results, so every overwrite of an
        # existing file failed with FS_NOT_OBSERVED even right after a read.
        read_write = (
            "Read /work/grant_b.txt with fs.read, then use fs.write to replace "
            "its content with the word three. Do both calls in this order."
        )
        for _ in range(2):
            code, out = run_task(read_write, session)
            assert code == 0, f"read-then-write failed: {out[-1500:]}"
            content = guest.run("cat /work/grant_b.txt 2>&1", timeout=30)
            if "three" in content:
                break
            assert "FS_NOT_OBSERVED" not in out, out[-1500:]
        assert "three" in content, f"overwrite after read did not land: {content[-400:]}"

        # 4. The grant does not bypass policy/sandbox.
        code, out = run_task(
            "Use the fs.write tool to write the file /etc/grant_denied.txt with the text x. "
            "Call the tool, do not answer directly.",
            session,
        )
        assert not file_exists("/etc/grant_denied.txt"), "grant bypassed the sandbox/policy"

        # 5. Revoke and verify the gate is back.
        revoked = run(f"harnessctl grants revoke {session} fs.write", timeout=60)
        assert "revoked 1 grant(s)" in revoked, revoked[-800:]
        code, out = run_task(PROMPTS[0].format(name="grant_c.txt", word="three"), session)
        assert code == 3, f"after revoke the write must need approval, got {code}: {out[-1500:]}"

        # 6. Transcript trail: grant, auto-pass and revoke events.
        assert transcript_count("approval.grant", session) > 0, "approval.grant missing"
        assert transcript_count("approval.auto_granted", session) > 0, (
            "approval.auto_granted missing"
        )
        assert transcript_count("approval.revoke", session) > 0, "approval.revoke missing"

        # 7. UI surface: /api/grants answers, the button ships, bad scope rejected.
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
        grants_api = run(
            f'wget -qO- "http://127.0.0.1:8090/api/grants?token={token}" 2>&1 || true',
            timeout=60,
        )
        assert '"grants"' in grants_api, grants_api[-800:]
        # The serial capture drops long bursts, so check markers in-guest. The
        # `""` in the marker keeps the echoed command from matching the check.
        js = run(
            f'wget -qO /tmp/app.js --header="Cookie: harnessui_token={token}" '
            '"http://127.0.0.1:8090/app.js"; '
            "if grep -q GRANTABLE_TOOLS /tmp/app.js && grep -q composerGrants /tmp/app.js; "
            'then echo GRANTS-UI""-OK; else echo GRANTS-UI""-MISSING; fi',
            timeout=60,
        )
        assert "GRANTS-UI-OK" in js, f"session button/chip missing in app.js: {js[-600:]}"
        bad_scope = run(
            "wget -qO- --header='Content-Type: application/json' "
            "--header='X-Harness-UI-Action: 1' "
            '--post-data=\'{"session":"s-grant-none","allow":true,'
            '"state_digest":"0000000000000000000000000000000000000000000000000000000000000000",'
            '"scope":"forever"}\' '
            f'"http://127.0.0.1:8090/api/approvals?token={token}" 2>&1 || true',
            timeout=60,
        )
        assert "HTTP/1.1 502" in bad_scope, bad_scope[-800:]

        print("APPROVAL-GRANTS PASS: approve --for-session, auto-pass, deny intact, revoke, audit, UI")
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
    except AssertionError as error:
        print(f"APPROVAL-GRANTS FAIL: {error}", file=sys.stderr)
        raise
