#!/usr/bin/env python3
"""Chaos scenarios for HarnessOS v1.1 hardening.

Scenarios:
  1. kill -9 llama-server  -> harnessd restarts it, health recovers
  2. kill -9 agentd        -> harnessd restarts it
  3. fill /work            -> fs.write fails gracefully, then cleanup
  4. power loss            -> SIGKILL QEMU, reboot, state/audit survive
  5. audit chain           -> still verifies after power loss

Run inside the build container (QEMU is required):
    ./tests/chaos/chaos.py
"""

import os
import re
import sys

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "guest"))

from runner import Guest, GuestError, require  # noqa: E402


def pid_of(guest, name):
    """PID by process name; the image has no `pidof`/`pgrep` applet."""
    output = guest.run(
        f"ps -o pid,args | awk '$2 ~ /{name}/ {{print $1; exit}}'", timeout=30
    )
    match = re.search(r"\b(\d{2,})\b", output)
    return match.group(1) if match else None


def kill_process(guest, name):
    pid = pid_of(guest, name)
    if pid:
        guest.run(f"kill -9 {pid}", timeout=30)
    return pid


def wait_until_ok(guest, attempts=120):
    text = ""
    for _ in range(attempts):
        text = guest.run("harnessctl health")
        if "overall: ok" in text:
            return text
        guest.run("sleep 2")
    # Keep the last health output: it names the component that stayed down.
    raise GuestError(
        f"health did not recover after {attempts} attempts; last health:\n{text.strip()}"
    )


def scenario_component_restart(guest):
    # llama-server is supervised by harnessd and restarted with backoff.
    kill_process(guest, "llama-server")
    text = wait_until_ok(guest)
    require("overall: ok" in text, "llama-server was not restarted", guest)
    status = guest.run("harnessctl status")
    require('"restarts":' in status, "status has no restarts counter", guest)
    require(
        '"name":"llama-server"' in status and '"state":"running"' in status,
        "llama-server is not running after kill -9",
        guest,
    )
    print("chaos: llama-server kill -9 -> restarted, health ok")

    kill_process(guest, "agentd")
    text = wait_until_ok(guest)
    require("overall: ok" in text, "agentd was not restarted", guest)
    print("chaos: agentd kill -9 -> restarted, health ok")


def scenario_disk_full(guest):
    # /work lives on the slot's ext4 root; fill it and check a tool error path.
    # Free space varies with the installed catalog, so a fixed 400 MiB write
    # may leave the disk at ~80%: keep writing 200 MiB chunks until df reports
    # the slot root as (almost) full (same pattern as system_roles_fault).
    guest.run("rm -f /work/fill*.bin")
    df = ""
    for i in range(12):
        # busybox set has no `dd`; `head -c` fills the rootfs until ENOSPC.
        guest.run(
            f"head -c 209715200 /dev/zero > /work/fill{i}.bin "
            "2>/dev/null || true",
            timeout=600,
        )
        df = guest.run("df -h /work | tail -1")
        if "100%" in df or "99%" in df or "full" in df.lower():
            break
    require("100%" in df or "99%" in df or "full" in df.lower(), f"/work is not full: {df}", guest)
    result = guest.run(
        "harnessctl tool-call fs.write '{\"path\":\"/work/after-full.txt\",\"content\":\"x\"}'"
    )
    require("error" in result.lower() or "no space" in result.lower(), "write on full disk did not fail", guest)

    # A full rootfs used to abort agentd with SIGABRT: the first log write hit
    # ENOSPC and `println!` panicked with panic = "abort". Logging is now
    # best-effort, so the agent may fail cleanly but must never abort and
    # harnessd must keep supervising.
    guest.run("harnessctl agent restart a-assistant", timeout=120)
    guest.run("sleep 5")
    supervisor_log = guest.run("cat /var/log/harness/harnessd.log")
    require(
        "signal: 6" not in supervisor_log,
        "agent aborted (SIGABRT) on a full rootfs instead of failing cleanly",
        guest,
    )
    require(pid_of(guest, "harnessd"), "harnessd died on a full rootfs", guest)
    print("chaos: disk full -> agent survives (no SIGABRT), harnessd alive")

    guest.run("rm -f /work/fill*.bin")
    recovered = guest.run("harnessctl tool-call fs.write '{\"path\":\"/work/after-full.txt\",\"content\":\"ok\"}'")
    require("ok" in recovered, "write did not recover after freeing disk space", guest)
    guest.run("rm -f /work/after-full.txt")
    listing = ""
    for _ in range(30):
        listing = guest.run("harnessctl agent list")
        if "a-assistant" in listing and "running" in listing:
            break
        guest.run("sleep 2")
    require("running" in listing, "assistant did not recover after disk cleanup", guest)
    print("chaos: disk full -> tool error, agent no SIGABRT, cleanup -> write/agent recover")


def scenario_power_loss():
    # First boot: leave a marker on the state layer, then SIGKILL QEMU.
    guest = Guest(slot="a")
    try:
        guest.wait_prompt()
        guest.run("echo crash-marker > /work/crash-marker.txt")
        guest.run("harnessctl tool-call calc '{\"expression\":\"6*7\"}'")
        guest.kill()
    finally:
        guest.close()
    print("chaos: QEMU SIGKILLed (power loss)")

    # Second boot: marker and audit chain must survive; services must come up.
    guest = Guest(slot="a")
    try:
        guest.wait_prompt()
        marker = guest.run("cat /work/crash-marker.txt")
        require("crash-marker" in marker, "file lost after power loss", guest)
        verify = guest.run("harnessctl logs --verify")
        require("hash-chain OK" in verify, "audit chain broken after power loss", guest)
        health = wait_until_ok(guest)
        require("overall: ok" in health, "health did not recover after power loss", guest)
        guest.poweroff()
    finally:
        guest.close()
    print("chaos: power loss -> state survives, audit chain OK, health ok")


def main():
    guest = Guest(slot="a")
    try:
        guest.wait_prompt()
        wait_until_ok(guest)
        scenario_component_restart(guest)
        scenario_disk_full(guest)
        guest.poweroff()
    finally:
        guest.close()
    scenario_power_loss()
    print("chaos: PASS")


if __name__ == "__main__":
    import shutil
    import tempfile

    repo = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
    disk = tempfile.mktemp(prefix="harness-chaos-disk-", suffix=".img")
    models = tempfile.mktemp(prefix="harness-chaos-models-", suffix=".img")
    state = tempfile.mktemp(prefix="harness-chaos-state-", suffix=".img")
    source_disk = os.path.join(repo, "image", "out", "harnessos.img")
    source_models = os.path.join(repo, "image", "out", "models.img")
    source_state = os.path.join(repo, "image", "out", "state.img")
    if os.path.exists(source_disk):
        shutil.copyfile(source_disk, disk)
        # Chaos writes to the guest disk; never mutate the shared artifact.
        os.environ["HARNESSOS_DISK"] = disk
    if os.path.exists(source_models):
        shutil.copyfile(source_models, models)
        os.environ["HARNESSOS_MODEL_IMG"] = models
    if os.path.exists(source_state):
        # The registry/audit layer is shared as well; both boots below must
        # see the same copy, but no other gate may see it at all.
        shutil.copyfile(source_state, state)
        os.environ["HARNESSOS_STATE_IMG"] = state
    ok = False
    try:
        main()
        ok = True
    except GuestError as error:
        print(f"chaos: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
    finally:
        if ok:
            for path in (disk, models, state):
                if os.path.exists(path):
                    os.unlink(path)
        else:
            # Post-mortem: the state layer holds the registry, audit and logs.
            print(
                f"chaos: kept artifacts disk={disk} state={state} models={models}",
                file=sys.stderr,
            )
