#!/usr/bin/env python3
"""P0 gate: agentd starts through AgentManager with full sandbox.

Asserts that the assistant is launched by `harnessd` with:
  * pre_exec sandbox: private mount namespace with read-only `/etc`;
  * drop to uid/gid 60042 (`harness-agent`);
  * cgroup attach (`cgroup.procs` contains the agent pid);
  * Landlock confinement applied (no `Landlock unavailable` line);
  * no SIGABRT restart loop.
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


def parse_json(text):
    start = text.find("{")
    end = text.rfind("}")
    if start < 0 or end <= start:
        raise ValueError(f"no JSON object in output: {text[-1000:]}")
    return json.loads(text[start:end + 1])


def mount_ns(guest, path):
    """Mount-namespace inode of `path`; the rootfs has no standalone readlink."""
    output = guest.run(f"ls -l {path}", timeout=30)
    match = re.search(r"mnt:\[(\d+)\]", output)
    if not match:
        raise GuestError(f"cannot read mount namespace of {path}: {output[-500:]}")
    return match.group(1)


def main():
    model_copy = tempfile.mktemp(prefix="harness-sandbox-models-", suffix=".img")
    disk_copy = tempfile.mktemp(prefix="harness-sandbox-disk-", suffix=".img")
    source_model = os.environ.get(
        "HARNESSOS_TEST_MODEL", os.path.join(REPO, "image", "out", "models.img")
    )
    if os.path.exists(source_model):
        shutil.copyfile(source_model, model_copy)
    source_disk = os.environ.get(
        "HARNESSOS_TEST_DISK", os.path.join(REPO, "image", "out", "harnessos.img")
    )
    if os.path.exists(source_disk):
        shutil.copyfile(source_disk, disk_copy)
    env = {"HARNESSOS_MODEL_IMG": model_copy}
    if os.path.exists(disk_copy):
        env["HARNESSOS_DISK"] = disk_copy
    guest = Guest(slot="a", boot_timeout=300, env=env)
    try:
        guest.wait_prompt(timeout=300)
        listed = ""
        for _ in range(60):
            listed = guest.run("harnessctl agent list", timeout=30)
            if "a-assistant" in listed and "running" in listed:
                break
            time.sleep(2)
        else:
            raise GuestError(f"assistant not running: {listed[-1000:]}")
        assert "a-assistant" in listed, listed[-1000:]

        record = parse_json(guest.run("harnessctl agent inspect a-assistant", timeout=30))
        acb = record["acb"]
        pid = acb["pid"]
        assert acb["state"] == "running", acb
        assert acb["cgroup_id"], acb
        cgroup = "/sys/fs/cgroup/harness/agents/a-assistant"

        status = guest.run(f"cat /proc/{pid}/status | grep '^Uid:'", timeout=30)
        assert "60042" in status, f"agent uid is not harness-agent: {status}"

        procs = guest.run(f"cat {cgroup}/cgroup.procs", timeout=30)
        assert str(pid) in procs, f"agent pid {pid} not in cgroup.procs: {procs}"

        agent_ns = mount_ns(guest, f"/proc/{pid}/ns/mnt")
        init_ns = mount_ns(guest, "/proc/1/ns/mnt")
        assert agent_ns != init_ns, (
            f"agent shares mount namespace with init: {agent_ns} == {init_ns}"
        )

        etc_mount = guest.run(
            f"grep ' /etc ' /proc/{pid}/mountinfo", timeout=30
        )
        assert " ro," in etc_mount, f"/etc is not read-only for the agent: {etc_mount}"

        agent_log = guest.run("cat /var/log/harness/a-assistant.log", timeout=30)
        assert "Landlock active" in agent_log, (
            f"Landlock not applied: {agent_log[-1000:]}"
        )
        assert "Landlock unavailable" not in agent_log, agent_log[-1000:]

        supervisor_log = guest.run("cat /var/log/harness/harnessd.log", timeout=30)
        assert "desktop mode" not in supervisor_log, supervisor_log[-1000:]

        # No restart loop: the same pid must still be alive after a few seconds.
        time.sleep(10)
        record = parse_json(guest.run("harnessctl agent inspect a-assistant", timeout=30))
        assert record["acb"]["pid"] == pid, (
            f"agent restarted: {pid} -> {record['acb']['pid']}"
        )
        assert record["acb"]["state"] == "running", record["acb"]
        print("PASS: agentd sandbox (uid 60042, mount ns, cgroup, Landlock)")
    finally:
        try:
            guest.poweroff(timeout=120)
        except Exception:
            guest.kill()


if __name__ == "__main__":
    main()
