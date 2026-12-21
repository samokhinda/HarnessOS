#!/usr/bin/env python3
"""Regression: /api/status stays responsive while a chat stream holds the broker.

The broker used to accept connections sequentially, so `agent.stream` (one model
generation) blocked every read-only `models.list`/`harness.status` call. The UI
then rendered '?' and '—' until the answer finished. Now the broker is
thread-per-connection; this gate posts a chat in the background and requires the
status endpoint to answer with the model list while generation is still running.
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


def main():
    model_copy = tempfile.mktemp(prefix="harness-cc-models-", suffix=".img")
    disk_copy = tempfile.mktemp(prefix="harness-cc-disk-", suffix=".img")
    state_copy = tempfile.mktemp(prefix="harness-cc-state-", suffix=".img")
    for source, target in [
        (os.path.join(OUT, "models.img"), model_copy),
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
        token_output = guest.run("cat /run/harness/ui.token", timeout=30)
        match = re.search(r"[0-9a-f]{64}", token_output)
        assert match, token_output[-800:]
        token = match.group(0)

        guest.run(
            "(wget -qO- --header='Content-Type: application/json' "
            "--post-data='{\"message\":\"Reply with OK\"}' "
            f"'http://127.0.0.1:8090/api/agui?token={token}' "
            ">/tmp/agui_bg.txt 2>&1 &); echo started",
            timeout=60,
        )
        started = time.time()
        status = guest.run(
            f'wget -qO- "http://127.0.0.1:8090/api/status?token={token}"',
            timeout=40,
        )
        elapsed = time.time() - started
        assert '"models"' in status and '"profiles"' in status, status[-1600:]
        assert '"error"' not in status.split('"models"')[1][:200], status[-1600:]
        assert elapsed < 30, f"status took {elapsed:.1f}s while chat was running"

        # Let the background generation finish so the guest shuts down cleanly.
        for _ in range(120):
            done = guest.run(
                "grep -c RUN_FINISHED /tmp/agui_bg.txt 2>/dev/null || true",
                timeout=30,
            )
            if re.search(r"\b[1-9]", done):
                break
            time.sleep(2)
        print(f"ui_chat_concurrency: PASS (status {elapsed:.1f}s during chat)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"ui_chat_concurrency: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
