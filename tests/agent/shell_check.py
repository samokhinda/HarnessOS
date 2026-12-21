#!/usr/bin/env python3
"""Guest check: POST /api/shell runs in the persistent toold sandbox."""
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
        copies[name] = tempfile.mktemp(prefix="harness-shell-" + name + "-", suffix=".img")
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
    try:
        guest.wait_prompt(timeout=300)
        token = ""
        for _ in range(90):
            out = guest.run("cat /run/harness/ui.token 2>/dev/null", timeout=30)
            match = re.search(r"[0-9a-f]{64}", out)
            if match:
                token = match.group(0)
                break
            time.sleep(2)
        if not token:
            raise GuestError("ui token missing")
        for _ in range(30):
            out = guest.run(
                f'wget -qO- "http://127.0.0.1:8090/api/status?token={token}"',
                timeout=30,
            )
            if '"harness"' in out:
                break
            time.sleep(1)
        else:
            raise GuestError("harnessui status unavailable")
        def shell_post(command, header=True):
            h = "--header='X-Harness-UI-Action: 1' " if header else ""
            payload = json.dumps({"command": command}).replace("'", "'\''")
            return guest.run(
                "wget -qO- --header='Content-Type: application/json' " + h +
                f"--post-data='{payload}' "
                f"'http://127.0.0.1:8090/api/shell?token={token}' 2>&1 || true",
                timeout=60,
            )
        profile = json.dumps({
            "kind": "profile", "name": "ui-check", "protocol": "openai",
            "provider": "Test", "base_url": "https://example.invalid/v1",
            "model": "ui-check-model", "api_key": "sk-ui-check",
            "egress": True, "use": False,
        })
        added = guest.run(
            "wget -qO- --header='Content-Type: application/json' "
            "--header='X-Harness-UI-Action: 1' "
            f"--post-data='{profile}' "
            f"'http://127.0.0.1:8090/api/models/add?token={token}' 2>&1 || true",
            timeout=90,
        )
        assert '"ok":true' in added, added[-1600:]
        guest.run("harnessctl llm remove-profile ui-check --purge-key", timeout=60)
        thinking = json.dumps({"enabled": True})
        thought = guest.run(
            "wget -qO- --header='Content-Type: application/json' "
            "--header='X-Harness-UI-Action: 1' "
            f"--post-data='{thinking}' "
            f"'http://127.0.0.1:8090/api/models/thinking?token={token}' 2>&1 || true",
            timeout=120,
        )
        assert '"ok":true' in thought, thought[-1600:]
        guest.run("harnessctl llm use --no-thinking", timeout=120)
        no_pending = guest.run("harnessctl approvals", timeout=30)
        assert "no pending approvals" in no_pending, no_pending[-800:]
        # P1.5 pending lives in the per-agent state, not the legacy root file.
        guest.run("mkdir -p /var/lib/harness/agents/a-assistant && "
                  "printf '%s' '{\"s-cli-test\":{\"tool\":\"fs.write\",\"arguments\":{\"path\":\"/work/x\"},\"state_digest\":\"abc\",\"created_ms\":1}}' "
                  "> /var/lib/harness/agents/a-assistant/sessions.pending.json", timeout=30)
        listed = guest.run("harnessctl approvals", timeout=30)
        assert "s-cli-test" in listed and "a-assistant" not in listed, listed[-800:]
        guest.run("rm -f /var/lib/harness/agents/a-assistant/sessions.pending.json", timeout=30)
        no_header = shell_post("printf no-header", header=False)
        assert "HTTP/1.1 400" in no_header, no_header[-800:]
        out = shell_post("printf shell-ok; pwd")
        assert "shell-ok" in out, out[-3000:]
        assert "/work" in out, out[-1200:]
        # Persistent shell keeps cwd between calls.
        guest.run("true", timeout=10)
        out2 = shell_post("pwd")
        assert "/work" in out2, out2[-1200:]
        print("SHELL PASS: shell-ok, /work, CSRF required")
    finally:
        try:
            guest.close()
        finally:
            for path in copies.values():
                try:
                    os.unlink(path)
                except FileNotFoundError:
                    pass


def json_escape(command):
    return command.replace("\\", "\\\\").replace("'", "'\\''")


if __name__ == "__main__":
    main()
