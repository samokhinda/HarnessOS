#!/usr/bin/env python3
"""OTel GenAI core gate: invoke_agent -> agent.step/chat spans."""
import json
import os
import re
import shutil
import sys
import tempfile
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402


def main():
    paths = {
        "model": tempfile.mktemp(prefix="harness-trace-model-", suffix=".img"),
        "disk": tempfile.mktemp(prefix="harness-trace-disk-", suffix=".img"),
        "state": tempfile.mktemp(prefix="harness-trace-state-", suffix=".img"),
    }
    for key, source in [
        ("model", "models.img"),
        ("disk", "harnessos.img"),
        ("state", "state.img"),
    ]:
        src = os.path.join(REPO, "image", "out", source)
        if os.path.exists(src):
            shutil.copyfile(src, paths[key])
    guest = Guest(
        slot="a",
        boot_timeout=300,
        env={
            "HARNESSOS_MODEL_IMG": paths["model"],
            "HARNESSOS_DISK": paths["disk"],
            "HARNESSOS_STATE_IMG": paths["state"],
        },
    )
    try:
        guest.wait_prompt(timeout=300)
        for _ in range(90):
            listing = guest.run("harnessctl agent list", timeout=30)
            socket = guest.run(
                "test -S /run/harness/agent.sock && echo agent-socket-ok",
                timeout=30,
            )
            if "a-assistant" in listing and "agent-socket-ok" in socket:
                break
            time.sleep(2)
        else:
            raise GuestError(f"assistant/socket missing: {listing[-800:]}")
        reply = ""
        for _ in range(12):
            reply = guest.run(
                'harnessctl run --json "Reply with the single word TRACE"', timeout=900
            )
            if '"status":"final"' in reply or '"answer"' in reply:
                break
            if "503" not in reply and "Loading model" not in reply and "cannot connect" not in reply:
                break
            time.sleep(5)
        match = re.search(r'"session"\s*:\s*"([^"]+)"', reply)
        assert match, reply[-1200:]
        session = match.group(1)
        trace = guest.run(f"harnessctl trace {session}", timeout=60)
        assert "invoke_agent" in trace, trace[-1200:]
        assert "agent.step" in trace, trace[-1200:]
        assert "chat " in trace, trace[-1200:]
        assert "tokens=" in trace, trace[-1200:]
        raw = guest.run(f"harnessctl trace {session} --json", timeout=60)
        data = json.loads(raw[raw.find("{"): raw.rfind("}") + 1])
        assert data["spans"], data
        root = next(span for span in data["spans"] if span["name"].startswith("invoke_agent"))
        assert root["attributes"]["gen_ai.operation.name"] == "invoke_agent"
        assert root["attributes"]["gen_ai.conversation.id"] == session
        assert root["attributes"]["harness.agent.id"]
        assert root["attributes"].get("gen_ai.agent.invocation.root") is True
        model = next(span for span in data["spans"] if span["name"].startswith("chat "))
        assert model["attributes"]["gen_ai.operation.name"] == "chat"
        assert model["attributes"]["gen_ai.request.model"]
        for span in data["spans"]:
            attrs = span.get("attributes", {})
            assert "prompt" not in json.dumps(attrs).lower(), span
        lifecycle = guest.run("harnessctl trace --agent a-assistant", timeout=60)
        assert "agent.spawn" in lifecycle, lifecycle[-2000:]
        print(f"trace: PASS (session {session}, step/model/tokens; lifecycle)")
        guest.poweroff()
    finally:
        guest.close()
        for path in paths.values():
            if os.path.exists(path):
                os.unlink(path)


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, ValueError, json.JSONDecodeError) as error:
        print(f"trace: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
