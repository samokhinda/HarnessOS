#!/usr/bin/env python3
"""QEMU gate: local and cloud agents receive the same routed ToolScope."""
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


def wait_ready(guest):
    for _ in range(120):
        health = guest.run("harnessctl health", timeout=60)
        if "overall: ok" in health:
            return
        time.sleep(3)
    raise GuestError("health timeout")


def transcript(guest, session):
    path = f"/var/lib/harness/agents/a-assistant/transcripts/{session}.jsonl"
    out = guest.run(f"cat {path} 2>/dev/null || true", timeout=30)
    events = []
    for line in out.splitlines():
        try:
            events.append(json.loads(line))
        except json.JSONDecodeError:
            pass
    return events


def request_tools(events):
    for event in events:
        if event.get("type") == "model.request":
            return list((event.get("data") or {}).get("tools") or [])
    return []


def wait_pending(guest, session):
    for _ in range(120):
        events = transcript(guest, session)
        if any(event.get("type") == "approval.request" for event in events):
            return events
        time.sleep(2)
    raise GuestError("approval request did not appear")


def test_model(guest, profile, prompt):
    guest.run(f"harnessctl agent model a-assistant {profile}", timeout=60)
    guest.run(f"harnessctl llm use {profile}", timeout=60)
    out = guest.run(
        f"harnessctl run --json '{prompt}' > /tmp/tool-scope-run.out 2>&1; "
        "echo EXIT=$?; cat /tmp/tool-scope-run.out",
        timeout=1200,
    )
    match = re.search(r'"session":\s*"(s-[0-9a-f]+)"', out)
    if not match:
        match = re.search(r'"session":\s*"([^"]+)"', out)
    assert match, out[-1200:]
    session = match.group(1)
    events = wait_pending(guest, session)
    tools = request_tools(events)
    assert "web.search" in tools, f"{profile}: web.search missing from {tools}"
    assert "tool.search" in tools, f"{profile}: tool.search missing from {tools}"
    assert "ask_user" in tools, f"{profile}: ask_user missing from {tools}"
    assert len(tools) <= 16, f"{profile}: scope too large: {tools}"
    approvals = [
        (event.get("data") or {}).get("tool")
        for event in events
        if event.get("type") == "approval.request"
    ]
    assert "web.search" in approvals, f"{profile}: {approvals}"
    return tools


def main():
    copies = {}
    for name in ("models.img", "harnessos.img", "state.img"):
        src = os.path.join(REPO, "image", "out", name)
        if not os.path.exists(src):
            continue
        copies[name] = tempfile.mktemp(prefix=f"tool-scopes-{name}-", suffix=".img")
        shutil.copyfile(src, copies[name])
    env = {"HARNESSOS_MODEL_IMG": copies["models.img"]}
    if "harnessos.img" in copies:
        env["HARNESSOS_DISK"] = copies["harnessos.img"]
    if "state.img" in copies:
        env["HARNESSOS_STATE_IMG"] = copies["state.img"]
    guest = Guest(slot="a", boot_timeout=1200, env=env)
    try:
        guest.wait_prompt(timeout=1200)
        wait_ready(guest)
        for _ in range(120):
            if "a-assistant" in guest.run("harnessctl agent list", timeout=30):
                break
            time.sleep(3)
        else:
            raise GuestError("a-assistant missing")
        prompt = "поищи в интернете информацию про 1С:Документооборот"
        requested = [
            profile.strip()
            for profile in os.environ.get(
                "TOOL_SCOPES_PROFILES", "deepseek,local"
            ).split(",")
            if profile.strip()
        ]
        scopes = {profile: test_model(guest, profile, prompt) for profile in requested}
        if "local" in scopes and "deepseek" in scopes:
            assert set(scopes["local"]) == set(scopes["deepseek"]), (
                f"local/cloud scope mismatch: {scopes}"
            )
        print("tool_scopes: profiles:", scopes)
        print("tool_scopes: PASS")
        guest.poweroff()
    finally:
        guest.close()
        for path in copies.values():
            if os.path.exists(path):
                os.unlink(path)


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, KeyError, json.JSONDecodeError) as error:
        print(f"tool_scopes: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
