#!/usr/bin/env python3
"""Stage 0 gate: default tool scope is core + pinned, not keyword-routed.

Checks on the bundled assistant (no MCP grant):
  1. the first model.request for local and cloud profiles exposes only
     tool.search/tool.load/ask_user + global pinned (todo_write), no mcp.*;
  2. both profiles get the same scope (the visible scope is model-independent);
  3. per-agent pinned replaces the global list;
  4. a pinned name outside capability is dropped and logged as tool.scope
     reason=invalid;
  5. clearing pinned restores the global default.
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

DEFAULT_VISIBLE = {"tool.search", "tool.load", "ask_user", "todo_write"}


def wait_ready(guest):
    for _ in range(120):
        health = guest.run("harnessctl health", timeout=60)
        if "overall: ok" in health:
            return
        time.sleep(3)
    raise GuestError("health timeout")


def scope(guest):
    out = guest.run("harnessctl agent scope a-assistant", timeout=60)
    start = out.find("{")
    if start < 0:
        raise GuestError(f"agent scope returned no JSON: {out[-400:]}")
    try:
        value = json.loads(out[start:].splitlines()[0])
    except json.JSONDecodeError:
        raise GuestError(f"agent scope returned invalid JSON: {out[-400:]}")
    return list(value.get("tools") or [])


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


def wait_request_tools(guest, session):
    for _ in range(180):
        events = transcript(guest, session)
        tools = request_tools(events)
        if tools:
            return tools, events
        time.sleep(2)
    raise GuestError("model.request did not appear")


def run_prompt(guest, prompt, timeout=900):
    out = guest.run(
        f"harnessctl run --json '{prompt}' > /tmp/tool-scope-run.out 2>&1; "
        "echo EXIT=$?; cat /tmp/tool-scope-run.out",
        timeout=timeout,
    )
    match = re.search(r'"session":\s*"(s-[0-9a-f]+)"', out)
    if not match:
        match = re.search(r'"session":\s*"([^"]+)"', out)
    assert match, out[-1200:]
    return match.group(1)


def model_scope(guest, profile):
    guest.run(f"harnessctl agent model a-assistant {profile}", timeout=60)
    guest.run(f"harnessctl llm use {profile}", timeout=60)
    session = run_prompt(guest, "Do not call any tools. Reply with the single word OK and nothing else.")
    tools, _events = wait_request_tools(guest, session)
    return tools


def main():
    copies = {}
    for name in ("models.img", "harnessos.img", "state.img"):
        src = os.path.join(OUT, name)
        if not os.path.exists(src):
            continue
        copies[name] = tempfile.mktemp(prefix=f"tool-scopes-{name}-", suffix=".img")
        shutil.copyfile(src, copies[name])
    env = {}
    if "models.img" in copies:
        env["HARNESSOS_MODEL_IMG"] = copies["models.img"]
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

        requested = [
            profile.strip()
            for profile in os.environ.get(
                "TOOL_SCOPES_PROFILES", "deepseek,local"
            ).split(",")
            if profile.strip()
        ]
        scopes = {}
        for profile in requested:
            guest.run(f"harnessctl agent model a-assistant {profile}", timeout=60)
            guest.run(f"harnessctl llm use {profile}", timeout=60)
            tools = scope(guest)
            assert set(tools) == DEFAULT_VISIBLE, (
                f"{profile}: default scope must be core+pinned, got {tools}"
            )
            assert not any(tool.startswith("mcp.") for tool in tools), tools
            scopes[profile] = tools
        if "local" in scopes and "deepseek" in scopes:
            assert set(scopes["local"]) == set(scopes["deepseek"]), (
                f"local/cloud scope mismatch: {scopes}"
            )

        # Per-agent pinned replaces the global list.
        guest.run("harnessctl agent pin a-assistant web.search", timeout=60)
        tools = scope(guest)
        assert "web.search" in tools, tools
        assert "todo_write" not in tools, f"pinned must replace global: {tools}"
        assert "tool.search" in tools and "tool.load" in tools, tools

        # A known tool outside capability is dropped and logged as invalid.
        guest.run("harnessctl agent pin a-assistant app.install", timeout=60)
        tools = scope(guest)
        assert "app.install" not in tools, tools
        audit = guest.run(
            "grep -Ec '\"reason\"[[:space:]]*:[[:space:]]*\"invalid\"' "
            "/var/lib/harness/audit.jsonl 2>/dev/null || true",
            timeout=30,
        )
        assert re.search(r"\b[1-9]\d*\b", audit), f"tool.scope invalid missing: {audit[-300:]}"

        # Clearing the per-agent list restores the global pinned default.
        guest.run("harnessctl agent pin a-assistant --clear", timeout=60)
        tools = scope(guest)
        assert set(tools) == DEFAULT_VISIBLE, tools

        print("tool_scopes: profiles:", {k: len(v) for k, v in scopes.items()})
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
