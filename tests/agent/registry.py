#!/usr/bin/env python3
"""P1 gate: assistant is a registry-managed ACB with cgroup lifecycle."""
import json
import os
import shutil
import sys
import tempfile
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402


def agent(guest, command, timeout=60):
    return guest.run(f"harnessctl agent {command}", timeout=timeout)


def parse_json(text):
    start = text.find("{")
    end = text.rfind("}")
    if start < 0 or end <= start:
        raise ValueError(f"no JSON object in output: {text[-1000:]}")
    return json.loads(text[start:end + 1])


def main():
    source_model = os.path.join(REPO, "image", "out", "models.img")
    model_copy = tempfile.mktemp(prefix="harness-registry-models-", suffix=".img")
    if os.path.exists(source_model):
        shutil.copyfile(source_model, model_copy)
    guest = Guest(
        slot="a",
        boot_timeout=300,
        env={"HARNESSOS_MODEL_IMG": model_copy} if os.path.exists(model_copy) else {},
    )
    try:
        guest.wait_prompt(timeout=300)
        listed = ""
        for _ in range(60):
            listed = agent(guest, "list")
            if "a-assistant" in listed:
                break
            time.sleep(2)
        else:
            raise GuestError(f"assistant not registered: {listed[-1000:]}")
        assert "running" in listed, listed[-1000:]
        assert "app" in listed, listed[-1000:]

        inspected = agent(guest, "inspect a-assistant")
        record = parse_json(inspected)
        acb = record["acb"]
        assert acb["id"] == "a-assistant", acb
        assert acb["kind"] == "app", acb
        assert acb["state"] == "running", acb
        assert acb["cgroup_id"] and acb["pid"], acb
        assert acb["generation"] >= 1, acb
        assistant_uid = guest.run(
            f"cat /proc/{acb['pid']}/status | grep '^Uid:'", timeout=30
        )
        assert "60042" in assistant_uid, assistant_uid[-500:]

        assert "agent freeze" in agent(guest, "freeze a-assistant")
        frozen = agent(guest, "inspect a-assistant")
        assert '"state": "suspended"' in frozen or '"state":"suspended"' in frozen, frozen[-1000:]
        assert "agent resume" in agent(guest, "resume a-assistant")
        resumed = agent(guest, "inspect a-assistant")
        assert '"state": "running"' in resumed or '"state":"running"' in resumed, resumed[-1000:]

        assert "agent restart" in agent(guest, "restart a-assistant")
        restarted = agent(guest, "inspect a-assistant")
        restarted_record = parse_json(restarted)["acb"]
        assert restarted_record["generation"] > acb["generation"], restarted_record
        assert restarted_record["state"] == "running", restarted_record

        assert "agent stop" in agent(guest, "stop a-assistant")
        stopped = parse_json(agent(guest, "inspect a-assistant"))["acb"]
        assert stopped["state"] == "terminated", stopped
        assert stopped["pid"] is None, stopped

        assert "agent restart" in agent(guest, "restart a-assistant")
        restarted_again = parse_json(agent(guest, "inspect a-assistant"))["acb"]
        assert restarted_again["generation"] > restarted_record["generation"], restarted_again
        assert restarted_again["state"] == "running", restarted_again
        print("registry: PASS (assistant ACB, cgroup, freeze/resume/stop/restart)")
        guest.poweroff()
    finally:
        guest.close()
        if os.path.exists(model_copy):
            os.unlink(model_copy)


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, json.JSONDecodeError, ValueError) as error:
        print(f"registry: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
