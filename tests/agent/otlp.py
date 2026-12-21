#!/usr/bin/env python3
"""O3 gate: in-guest OTLP/HTTP exporter reaches a loopback collector."""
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
        guest.run(
            "rm -f /tmp/otlp.txt; (nc -l -p 4318 > /tmp/otlp.txt 2>&1 &) ; echo started",
            timeout=30,
        )
        time.sleep(1)
        probe = guest.run(
            "harnessctl otel-probe http://127.0.0.1:4318/v1/traces",
            timeout=60,
        )
        assert "span exported" in probe, probe[-800:]
        time.sleep(1)
        captured = guest.run("cat /tmp/otlp.txt", timeout=30)
        assert "resourceSpans" in captured or "scopeSpans" in captured, captured[-1500:]
        assert "otel-probe" in captured, captured[-1500:]
        print("otlp: PASS (loopback collector received a GenAI span)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"otlp: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
