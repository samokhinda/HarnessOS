#!/usr/bin/env python3
"""B3 gate: active profile/model status, doctor, local/cloud switch persistence."""
import os
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402


def wait_ready(guest):
    guest.wait_prompt(timeout=300)
    health = ""
    for _ in range(80):
        health = guest.run("harnessctl health", timeout=120)
        if "overall: ok" in health:
            break
        time.sleep(3)
    else:
        raise GuestError(f"health not ok: {health[-800:]}")
    # `health: ok` can precede the first llmgw spawn (harnessd retries with
    # backoff), so wait for doctor to confirm the gateway is actually up.
    doctor = ""
    for _ in range(40):
        doctor = guest.run("harnessctl doctor", timeout=120)
        if "doctor: OK" in doctor:
            return
        time.sleep(3)
    raise GuestError(f"doctor not ok: {doctor[-800:]}")


def main():
    disk = os.environ.get("HARNESSOS_DISK", "")
    guest = Guest(slot="a", env={"HARNESSOS_DISK": disk} if disk else None, boot_timeout=300)
    try:
        wait_ready(guest)
        doctor = guest.run("harnessctl doctor", timeout=120)
        assert "doctor: OK" in doctor, doctor[-1500:]
        status = guest.run("harnessctl llm status", timeout=60)
        assert "active profile:" in status, status[-1000:]
        assert "model:" in status and "egress:" in status, status[-1000:]
        # The beta image has deepseek configured; a clean CI image may be local.
        active = next(
            (line for line in status.splitlines() if "active profile:" in line), ""
        )
        assert ("deepseek" in active) or ("local" in active), active

        guest.run("harnessctl llm use local", timeout=60)
        local = guest.run("harnessctl llm status", timeout=60)
        assert "active profile: local" in local, local[-1000:]

        guest.poweroff()
    finally:
        guest.close()

    # Same disk: active profile must survive reboot.
    guest = Guest(slot="a", env={"HARNESSOS_DISK": disk} if disk else None, boot_timeout=300)
    try:
        wait_ready(guest)
        persisted = guest.run("harnessctl llm status", timeout=60)
        assert "active profile: local" in persisted, persisted[-1200:]

        # Generic profile: protocol + connection parameters; no vendor presets.
        guest.run("printf 'sk-gate-test\\n' > /tmp/gate.key", timeout=30)
        added = guest.run(
            "harnessctl llm add-profile gateprof --protocol openai "
            "--provider 'Gate Cloud' --base-url https://127.0.0.1:9/v1 "
            "--model gate-model --key-file /tmp/gate.key --egress",
            timeout=120,
        )
        assert "added/updated" in added, added[-1200:]
        listed = guest.run("harnessctl llm list", timeout=60)
        assert "gateprof" in listed and "Gate Cloud" in listed, listed[-1200:]
        guest.run("harnessctl llm use gateprof", timeout=60)
        switched = guest.run("harnessctl llm status", timeout=60)
        assert "active profile: gateprof" in switched, switched[-1200:]
        # DeepSeek stays the beta default when its key is provisioned.
        if "deepseek" in listed:
            guest.run("harnessctl llm use deepseek", timeout=60)
            back = guest.run("harnessctl llm status", timeout=60)
            assert "active profile: deepseek" in back, back[-1200:]
        guest.run("harnessctl llm use local", timeout=60)
        guest.run("harnessctl llm remove-profile gateprof --purge-key", timeout=60)
        doctor = guest.run("harnessctl doctor", timeout=120)
        assert "doctor: OK" in doctor, doctor[-1500:]

        # The key is in state, but must never leak into audit/logs/transcript.
        leak = guest.run(
            "if grep -R 'sk-' /var/log/harness /var/lib/harness/audit.jsonl "
            "/var/lib/harness/transcripts >/dev/null 2>&1; then echo LEAK; else echo CLEAN; fi",
            timeout=60,
        )
        assert "CLEAN" in leak, leak[-1000:]
        print("model_switch: PASS (doctor, status, generic profile, local/cloud persistence, no key leak)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"model_switch: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
