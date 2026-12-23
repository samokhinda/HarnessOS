#!/usr/bin/env python3
"""1.8 gate: MCP Content-Length server exposed as mcp.<server>.<tool>."""
import os
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402


def main():
    guest = Guest(slot="a", boot_timeout=300)
    try:
        guest.wait_prompt(timeout=300)
        for _ in range(90):
            health = guest.run("harnessctl health", timeout=120)
            if "overall: ok" in health:
                break
            time.sleep(3)
        else:
            raise GuestError(f"health did not become ok: {health[-600:]}")
        tools = guest.run("harnessctl tools", timeout=120)
        assert "mcp.mcp-echo.echo" in tools, tools[-1200:]
        # Global catalog keeps MCP, but the default assistant has no grant.
        inspect = guest.run("harnessctl agent inspect a-assistant", timeout=60)
        assert "mcp." not in inspect, inspect[-1200:]
        result = guest.run(
            "harnessctl tool-call mcp.mcp-echo.echo '{\"text\":\"hello\"}'",
            timeout=120,
        )
        assert "echo: hello" in result, result[-1200:]
        # Preinstalled demo MCP server: echo + deterministic offline weather.
        demo_echo = guest.run(
            "harnessctl tool-call mcp.mcp-demo.echo '{\"text\":\"hello\"}'",
            timeout=120,
        )
        assert "echo: hello" in demo_echo, demo_echo[-1200:]
        demo_weather = guest.run(
            "harnessctl tool-call mcp.mcp-demo.weather '{\"city\":\"Moscow\"}'",
            timeout=120,
        )
        assert "Weather in Moscow" in demo_weather, demo_weather[-1200:]
        assert "12" in demo_weather, demo_weather[-1200:]
        print("mcp: PASS (framed MCP servers, namespaced tools, echo + weather)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"mcp: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
