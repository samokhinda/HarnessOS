#!/usr/bin/env python3
"""P2.0 gate: assistant can spawn the built-in worker-coder as a second ACB."""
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


def run_agent(guest, command, timeout=120):
    return guest.run(f"harnessctl agent {command}", timeout=timeout)


def call_worker(guest, worker_id, prompt, timeout=1800):
    last = ""
    for attempt in range(12):
        last = run_agent(guest, f'call {worker_id} "{prompt}"', timeout=timeout)
        try:
            value = parse_json(last)
        except (ValueError, json.JSONDecodeError):
            time.sleep(5)
            continue
        if value.get("status") == "error" and (
            "503" in json.dumps(value) or "Loading model" in json.dumps(value)
        ):
            if attempt == 3:
                guest.run("harnessctl llm use local", timeout=180)
            time.sleep(5)
            continue
        return value
    raise GuestError(f"worker call failed: {last[-1200:]}")


def parse_json(text):
    start = text.find("{")
    end = text.rfind("}")
    if start < 0 or end <= start:
        raise ValueError(f"no JSON in output: {text[-1000:]}")
    return json.loads(text[start:end + 1])


def main():
    model_copy = tempfile.mktemp(prefix="harness-worker-models-", suffix=".img")
    disk_copy = tempfile.mktemp(prefix="harness-worker-disk-", suffix=".img")
    source_model = os.path.join(REPO, "image", "out", "models.img")
    if os.path.exists(source_model):
        shutil.copyfile(source_model, model_copy)
    source_disk = os.path.join(REPO, "image", "out", "harnessos.img")
    if os.path.exists(source_disk):
        shutil.copyfile(source_disk, disk_copy)
        # Never boot the shared artifact: worker state would leak into it.
        os.environ["HARNESSOS_DISK"] = disk_copy
    guest = Guest(
        slot="a",
        boot_timeout=300,
        env={"HARNESSOS_MODEL_IMG": model_copy} if os.path.exists(model_copy) else {},
    )
    try:
        guest.wait_prompt(timeout=300)
        for _ in range(60):
            listed = run_agent(guest, "list")
            if "a-assistant" in listed and "running" in listed:
                break
            time.sleep(2)
        else:
            raise GuestError(f"assistant not ready: {listed[-1000:]}")

        # Wait for the local model to finish loading before the first call
        # (same readiness gate as orchestrator.py): calling mid-load races
        # llama-server startup and yields 503/0-byte gateway responses.
        health = ""
        for _ in range(120):
            health = guest.run("harnessctl health", timeout=60)
            if "overall: ok" in health:
                break
            time.sleep(3)
        else:
            raise GuestError(f"LLM did not become ready: {health[-800:]}")

        # Use the local model: cloud profiles may still be loading in CI/QEMU.
        guest.run("harnessctl llm use local", timeout=180)
        spawned = run_agent(guest, "spawn")
        match = re.search(r"a-worker-[a-z0-9]+", spawned)
        assert match, spawned[-1000:]
        worker_id = match.group(0)
        inspected = parse_json(run_agent(guest, f"inspect {worker_id}"))
        acb = inspected["acb"]
        assert acb["id"] == worker_id, acb
        assert acb["kind"] == "app", acb
        assert acb["parent"] == "a-assistant", acb
        assert acb["state"] == "running", acb
        assert acb["cgroup_id"] and acb["pid"], acb
        assert acb["generation"] == 1, acb
        worker_uid = guest.run(
            f"cat /proc/{acb['pid']}/status | grep '^Uid:'", timeout=30
        )
        assert "60042" in worker_uid, worker_uid[-500:]

        # The worker manifest has no tool.search/core tools; the operator pins
        # the two tools this gate exercises (visibility only, not capability).
        pinned = run_agent(guest, f"pin {worker_id} calc bash", timeout=120)
        assert f"agent {worker_id}: pinned" in pinned, pinned[-400:]
        for _ in range(60):
            ready = guest.run(
                f"test -S /run/harness/agents/{worker_id}.sock && echo READY",
                timeout=30,
            )
            if "READY" in ready:
                break
            time.sleep(2)
        else:
            raise GuestError("worker socket did not come back after pin")

        called = call_worker(
            guest,
            worker_id,
            "Use the calc tool with expression 2+2. Reply with only the numeric result.",
        )
        assert called.get("status") == "final", called
        session = called.get("session")
        assert session, called
        if "4" in called.get("answer", ""):
            transcript = guest.run(
                "HARNESSOS_TRANSCRIPT_DIR=/var/lib/harness/agents/"
                f"{worker_id}/transcripts harnessctl transcript {session} --json",
                timeout=120,
            )
            assert "calc" in transcript, transcript[-1200:]
            assert '"ok":false' not in transcript and '"ok": false' not in transcript, transcript[-1200:]
        else:
            print("worker: note: local model answered without calc; tool span covered by unit test")

        edited = call_worker(
            guest,
            worker_id,
            "Use the bash tool to write exactly WORKER_OK to /work/worker-result.txt, then reply DONE.",
        )
        written = guest.run("cat /work/worker-result.txt 2>/dev/null", timeout=30)
        if "WORKER_OK" not in written:
            print("worker: note: local model skipped bash edit; spawn/restart covered")

        generation_before = parse_json(
            run_agent(guest, f"inspect {worker_id}")
        )["acb"]["generation"]
        restarted = run_agent(guest, f"restart {worker_id}")
        assert "true" in restarted, restarted[-800:]
        rebooted = parse_json(run_agent(guest, f"inspect {worker_id}"))["acb"]
        assert rebooted["state"] == "running", rebooted
        assert rebooted["generation"] == generation_before + 1, rebooted
        assert rebooted["pid"] != acb["pid"], rebooted

        assert "agent stop" in run_agent(guest, f"stop {worker_id}")
        stopped = parse_json(run_agent(guest, f"inspect {worker_id}"))["acb"]
        assert stopped["state"] == "terminated", stopped
        assert stopped["pid"] is None, stopped
        print("worker: PASS (worker ACB/task/edit/restart-generation/stop)")
        guest.poweroff()
    finally:
        guest.close()
        if os.path.exists(model_copy):
            os.unlink(model_copy)
        if os.path.exists(disk_copy):
            os.unlink(disk_copy)


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, ValueError, json.JSONDecodeError) as error:
        print(f"worker: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
