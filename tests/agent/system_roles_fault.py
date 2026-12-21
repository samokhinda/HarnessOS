#!/usr/bin/env python3
"""S8 gate: all five system roles survive kill and a full root filesystem.

Scenarios:
  1. kill each role (stored/logd/guardd/updated/netd) -> supervisor restarts
     it and the role answers `status` again;
  2. fill the slot rootfs -> no role dies with SIGABRT (best-effort logging),
     harnessd keeps supervising; after cleanup every role answers again.

Uses private copies of the shared images (like tests/chaos/chaos.py) so a
live user QEMU is never touched.
"""
import os
import shutil
import sys
import tempfile
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402

ROLES = ("stored", "logd", "guardd", "updated", "netd")
# Capitalised role labels as printed by `<role> status`.
LABELS = {
    "stored": "Stored",
    "logd": "Logd",
    "guardd": "Guardd",
    "updated": "Updated",
    "netd": "Netd",
}


def wait_health(guest):
    health = ""
    for _ in range(90):
        health = guest.run("harnessctl health", timeout=120)
        if "overall: ok" in health:
            return
        time.sleep(3)
    raise GuestError(f"health did not become ok: {health[-600:]}")


def role_status(guest, role, attempts=30):
    """Poll `<role> status` until the role answers (supervisor backoff)."""
    out = ""
    for _ in range(attempts):
        out = guest.run(f"harnessctl system-call {role} status '{{}}'", timeout=60)
        if LABELS[role] in out:
            return out
        time.sleep(2)
    raise GuestError(f"role {role} did not answer status: {out[-600:]}")


def kill_role(guest, role):
    killed = guest.run(
        "for p in /proc/[0-9]*; do "
        "cmd=$(tr '\\0' ' ' < $p/cmdline 2>/dev/null); "
        f"case \"$cmd\" in *'--role {role}'*) kill ${{p##*/}};; esac; "
        "done; echo killed",
        timeout=30,
    )
    assert "killed" in killed, killed[-500:]


def scenario_restart_all_roles(guest):
    for role in ROLES:
        role_status(guest, role)
        kill_role(guest, role)
        time.sleep(3)
        role_status(guest, role)
        print(f"system-roles-fault: {role} killed -> restarted")


def scenario_fill_disk_roles(guest):
    # Rootfs free space varies with the installed catalog; keep writing
    # 200 MiB chunks until df reports the slot root as (almost) full.
    df = ""
    for i in range(12):
        guest.run(
            f"head -c 209715200 /dev/zero > /work/fill{i}.bin "
            "2>/dev/null || true",
            timeout=600,
        )
        df = guest.run("df -h /work | tail -1")
        if "100%" in df or "99%" in df or "full" in df.lower():
            break
    assert "100%" in df or "99%" in df or "full" in df.lower(), f"not full: {df}"

    # Poke every role while the disk is full: status replies may degrade, but
    # no process may abort on a failed log write (panic = "abort" + ENOSPC).
    for role in ROLES:
        guest.run(f"harnessctl system-call {role} status '{{}}'", timeout=60)
    time.sleep(3)
    log = guest.run("cat /var/log/harness/harnessd.log")
    assert "signal: 6" not in log, "a system role aborted (SIGABRT) on a full rootfs"
    harnessd = guest.run(
        "ps -o pid,args | awk '$2 ~ /harnessd/ {print $1; exit}'", timeout=30
    )
    assert harnessd.strip(), "harnessd died on a full rootfs"
    print("system-roles-fault: disk full -> no SIGABRT, harnessd alive")

    guest.run("rm -f /work/fill*.bin")
    for role in ROLES:
        role_status(guest, role)
    print("system-roles-fault: cleanup -> all roles answer again")


def main():
    guest = Guest(slot="a", boot_timeout=300)
    try:
        guest.wait_prompt(timeout=300)
        wait_health(guest)
        time.sleep(2)
        scenario_restart_all_roles(guest)
        scenario_fill_disk_roles(guest)
        print("system-roles-fault: PASS")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    disk = tempfile.mktemp(prefix="harness-roles-disk-", suffix=".img")
    models = tempfile.mktemp(prefix="harness-roles-models-", suffix=".img")
    state = tempfile.mktemp(prefix="harness-roles-state-", suffix=".img")
    out = os.path.join(REPO, "image", "out")
    for src, dst, env in (
        ("harnessos.img", disk, "HARNESSOS_DISK"),
        ("models.img", models, "HARNESSOS_MODEL_IMG"),
        ("state.img", state, "HARNESSOS_STATE_IMG"),
    ):
        src = os.path.join(out, src)
        if os.path.exists(src):
            shutil.copyfile(src, dst)
            os.environ[env] = dst
    ok = False
    try:
        main()
        ok = True
    except (GuestError, AssertionError) as error:
        print(f"system-roles-fault: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
    finally:
        if ok:
            for path in (disk, models, state):
                if os.path.exists(path):
                    os.unlink(path)
        else:
            print(
                f"system-roles-fault: kept artifacts disk={disk} state={state}",
                file=sys.stderr,
            )