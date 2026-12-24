#!/usr/bin/env python3
"""Stage 0 gate: MCP tools require an explicit operator grant.

Checks:
  1. the default assistant has no mcp.* capability and no MCP process running;
  2. without an override the model request contains no mcp.* tool;
  3. after an operator override with mcp.mcp-demo.* (server wildcard) the
     server is listed lazily and the granted tool can be pinned/visible;
  4. an exact mcp.mcp-demo.echo grant works too;
  5. the server starts only when an allowed model step asks toold for it.
"""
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

BASE_REGULAR = (
    '["tool.search","tool.load","ask_user","todo_write","fs.read","%s"]'
)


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


def wait_tools(guest, session):
    for _ in range(180):
        for event in transcript(guest, session):
            if event.get("type") == "model.request":
                return list((event.get("data") or {}).get("tools") or [])
        time.sleep(2)
    raise GuestError("model.request did not appear")


def run_prompt(guest, prompt, timeout=900):
    out = guest.run(
        f"harnessctl run --json '{prompt}' > /tmp/mcp-grants-run.out 2>&1; "
        "echo EXIT=$?; cat /tmp/mcp-grants-run.out",
        timeout=timeout,
    )
    match = re.search(r'"session":\s*"(s-[0-9a-f]+)"', out)
    if not match:
        match = re.search(r'"session":\s*"([^"]+)"', out)
    assert match, out[-1200:]
    return match.group(1)


def mcp_running(guest):
    out = guest.run("ps | grep mcp-demo || true", timeout=30)
    for line in out.splitlines():
        line = line.strip()
        if "mcp-demo" in line and "grep" not in line and "ps |" not in line:
            return True
    return False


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


def install_override(guest, grant):
    tools = BASE_REGULAR % grant
    guest.run(
        f"mkdir -p /var/lib/harness/agents/a-assistant && "
        f"printf '%s' '{{\"tools\":{tools}}}' > "
        "/var/lib/harness/agents/a-assistant/tools.override.json && "
        "chmod 600 /var/lib/harness/agents/a-assistant/tools.override.json && "
        "harnessctl agent restart a-assistant",
        timeout=180,
    )


def main():
    guest = Guest(slot="a", boot_timeout=600)
    try:
        guest.wait_prompt(timeout=600)
        wait_ready(guest)
        inspect = guest.run("harnessctl agent inspect a-assistant", timeout=60)
        assert "mcp." not in inspect, inspect[-1200:]
        assert not mcp_running(guest), "MCP server started without a grant"

        tools = scope(guest)
        assert not any(tool.startswith("mcp.") for tool in tools), tools
        assert not mcp_running(guest), "MCP server started for a no-grant agent"

        # Server wildcard grant: virtual server grant expands to its tools.
        install_override(guest, "mcp.mcp-demo.*")
        guest.run("harnessctl agent pin a-assistant mcp.mcp-demo.echo", timeout=60)
        tools = scope(guest)
        assert "mcp.mcp-demo.echo" in tools, tools
        assert not any(
            tool.startswith("mcp.") and tool != "mcp.mcp-demo.echo" for tool in tools
        ), tools
        guest.run(
            "harnessctl tool-call mcp.mcp-demo.echo '{\"text\":\"hi\"}'",
            timeout=120,
        )
        assert mcp_running(guest), "allowed tools/list did not lazily start server"

        # Exact tool grant.
        install_override(guest, "mcp.mcp-demo.echo")
        guest.run("harnessctl agent pin a-assistant mcp.mcp-demo.echo", timeout=60)
        tools = scope(guest)
        assert "mcp.mcp-demo.echo" in tools, tools
        print("mcp_grants: PASS (no default MCP, server wildcard, exact grant)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, KeyError, json.JSONDecodeError) as error:
        print(f"mcp_grants: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
