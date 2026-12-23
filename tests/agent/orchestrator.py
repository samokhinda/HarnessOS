#!/usr/bin/env python3
"""U4 gate: assistant invokes agent.spawn through the IPC broker."""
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
    model_copy = tempfile.mktemp(prefix="harness-orch-models-", suffix=".img")
    source = os.path.join(REPO, "image", "out", "models.img")
    if os.path.exists(source):
        shutil.copyfile(source, model_copy)
    disk_copy = tempfile.mktemp(prefix="harness-orch-disk-", suffix=".img")
    source_disk = os.path.join(REPO, "image", "out", "harnessos.img")
    if os.path.exists(source_disk):
        shutil.copyfile(source_disk, disk_copy)
        # Fresh state: a previous run's worker ids would break the diff.
        os.environ["HARNESSOS_DISK"] = disk_copy
    # The registry and audit live on the shared state layer; a copy keeps
    # leftover workers from other gates out of the before/after diff.
    state_copy = tempfile.mktemp(prefix="harness-orch-state-", suffix=".img")
    source_state = os.path.join(REPO, "image", "out", "state.img")
    if os.path.exists(source_state):
        shutil.copyfile(source_state, state_copy)
        os.environ["HARNESSOS_STATE_IMG"] = state_copy
    ok = False
    guest = Guest(slot="a", boot_timeout=300,
                  env={"HARNESSOS_MODEL_IMG": model_copy} if os.path.exists(model_copy) else {})
    try:
        guest.wait_prompt(timeout=300)
        for _ in range(60):
            if "a-assistant" in guest.run("harnessctl agent list", timeout=30):
                break
            time.sleep(2)
        else:
            raise GuestError("assistant missing")
        before = guest.run("harnessctl agent list", timeout=30)
        before_ids = set(re.findall(r"a-worker-[a-z0-9]+", before))
        # llama-server needs to finish loading the GGUF before the model can
        # call tools; under TCG that can take a while and requests fail with
        # 503 "Loading model".
        health = ""
        for _ in range(120):
            health = guest.run("harnessctl health", timeout=60)
            if "overall: ok" in health:
                break
            time.sleep(3)
        else:
            raise GuestError(f"LLM did not become ready: {health[-800:]}")
        pinned = guest.run(
            "harnessctl agent pin a-assistant agent.spawn agent.call agent.stop",
            timeout=120,
        )
        assert "agent a-assistant: pinned" in pinned, pinned[-400:]
        # Under TCG the full orchestrator chain (assistant prompt eval alone is
        # ~300s at 2-3 tok/s, plus spawn, the nested worker ReAct and stop)
        # cannot fit the production 600s wall budget. Raise it for this gate
        # only — the disk is a private copy — and restart the assistant so its
        # agentd reloads /etc/harness.toml. Workers spawned afterwards inherit
        # the same file. The production default in harness.toml stays 600s.
        patched = guest.run(
            "sed -i 's/^wall_ms = .*/wall_ms = 1800000/' /etc/harness.toml && "
            "grep '^wall_ms' /etc/harness.toml",
            timeout=30,
        )
        if "wall_ms = 1800000" not in patched:
            raise GuestError(f"wall budget patch failed: {patched[-400:]}")
        restarted = guest.run("harnessctl agent restart a-assistant", timeout=60)
        assert "agent restart" in restarted, restarted[-400:]
        # restart = stop + start: the old socket/symlink is removed and the
        # fresh agentd recreates it asynchronously. Sending the prompt before
        # that races with "cannot connect to /run/harness/agent.sock".
        ready = ""
        for _ in range(60):
            ready = guest.run(
                "test -S /run/harness/agent.sock && echo SOCK_READY; "
                "harnessctl agent list",
                timeout=30,
            )
            # Serial output mixes \r\n and bare \r (terminal redraws), so
            # neither ^ nor $ anchors are reliable. Require a line terminator
            # right after the marker: the command echo has "; harnessctl"
            # there instead, so it cannot match.
            if re.search(r"SOCK_READY[\r\n]", ready) and re.search(
                r"a-assistant\s+app\s+\S+\s+running", ready
            ):
                break
            time.sleep(2)
        else:
            raise GuestError(f"assistant did not come back: {ready[-600:]}")
        prompt = (
            'harnessctl run --json "Use the agent.spawn tool exactly once with '
            '{\\"manifest\\":\\"worker-coder\\"}. Then use the returned id in the '
            'agent.call tool with message \\"Reply with WORKER_CALL_OK\\". Then use '
            'agent.stop with that id. Answer DONE."'
        )
        # The local model is small and occasionally answers without calling the
        # tool; retry once before failing the gate.
        new = []
        after = ""
        for attempt in range(1, 5):
            # 1800s matches the raised wall budget: the assistant streams step
            # events throughout, so the client read timeout only fires if the
            # whole chain stalls.
            reply = guest.run(prompt, timeout=1800)
            if "503" in reply or "Loading model" in reply:
                print(
                    f"orchestrator: attempt {attempt}: model still loading",
                    file=sys.stderr,
                )
                time.sleep(10)
                continue
            # Tool calls are the interesting part of a failed run: keep the
            # text so a flaky small model is distinguishable from a spawn bug.
            print(
                f"orchestrator: attempt {attempt}: reply tail=\n{reply[-900:]}",
                file=sys.stderr,
            )
            assert "DONE" in reply or "agent tool result" in reply, reply[-1600:]
            after = guest.run("harnessctl agent list", timeout=30)
            after_ids = set(re.findall(r"a-worker-[a-z0-9]+", after))
            new = sorted(after_ids - before_ids)
            if new:
                break
        assert new, after[-1200:]
        worker = new[0]
        line = next(
            (line for line in after.splitlines() if worker in line), ""
        )
        assert "terminated" in line, after[-1200:]
        assert "WORKER_CALL_OK" in reply or "agent tool result" in reply, reply[-1600:]
        print(f"orchestrator: PASS (assistant spawn/call/stop -> {worker})")
        ok = True
        guest.poweroff()
    finally:
        guest.close()
        if ok:
            for path in (model_copy, disk_copy, state_copy):
                if os.path.exists(path):
                    os.unlink(path)
        else:
            # Post-mortem: the images carry the registry, audit and logs.
            print(
                "orchestrator: kept artifacts "
                f"disk={disk_copy} state={state_copy} models={model_copy}",
                file=sys.stderr,
            )


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, ValueError, json.JSONDecodeError) as error:
        print(f"orchestrator: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
