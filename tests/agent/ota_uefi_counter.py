#!/usr/bin/env python3
"""UEFI anti-rollback counter gate: HarnessSecurityVersion survives a state wipe.

Uses persistent OVMF NVRAM (HARNESSOS_NVRAM_PERSIST=1, same as ota_rollback.py)
across two boots:

  Boot 1: apply security_version=2 -> update-apply writes both the state
  file and the UEFI variable (efivarfs). Then wipe the ENTIRE state
  counter directory to simulate a formatted/recreated state partition.

  Boot 2: with the state file gone, downgrade to v1 must still be
  rejected on both verify paths (system-agent and direct update-apply),
  because the NVRAM variable still holds 2. Equal version (2) verifies.

The gate ends with update.rollback so the ESP ota-request never points at
the (deliberately trashed) inactive slot for the next gate.
"""
import os
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402

NVRAM = os.path.join(REPO, "image", "out", "OVMF_VARS.persist")
SEED = "22" * 32
VAR = (
    "/sys/firmware/efi/efivars/"
    "HarnessSecurityVersion-7f4c2a10-6d4e-4f4a-9c2a-4841524e4553"
)
ENV = {"HARNESSOS_NVRAM_PERSIST": "1"}
GUEST = None


def wait_health(guest):
    for _ in range(90):
        health = guest.run("harnessctl health", timeout=120)
        if "overall: ok" in health:
            return
        time.sleep(3)
    raise GuestError(f"health did not become ok: {health[-600:]}")


def build(guest, out, extra=""):
    built = guest.run(
        f"harnessctl ota build /work/ota-payload /work/{out} "
        f"--seed {SEED} --compression none {extra}",
        timeout=180,
    )
    assert "ota package" in built, built[-1200:]


def call(guest, method, path):
    return guest.run(
        f"harnessctl system-call updated {method} '{{\"path\":\"{path}\"}}'",
        timeout=180,
    )


def boot1():
    global GUEST
    guest = Guest(slot="a", boot_timeout=300, env=ENV)
    GUEST = guest
    guest.wait_prompt(timeout=300)
    wait_health(guest)

    # efivarfs must be mounted by pid1 on this EFI boot.
    mounted = guest.run("mount | grep efivarfs", timeout=30)
    assert "efivarfs" in mounted and "efivars" in mounted, mounted[-800:]

    # Markers echoed with quotes: only real output has the bare marker.
    prepared = guest.run(
        "rm -rf /work/ota* /var/lib/harness/update && mkdir -p /work && "
        "head -c 8388608 /dev/zero > /work/ota-payload && "
        f"harnessctl ota pubkey --seed {SEED} > /etc/harness/trust/update.pub "
        '&& echo PREP""-OK',
        timeout=120,
    )
    assert "PREP-OK" in prepared, prepared[-1200:]

    # Fresh NVRAM: the variable must not exist before the first apply.
    absent = guest.run(f"test -f {VAR} || echo VAR""-ABSENT", timeout=30)
    assert "VAR-ABSENT" in absent, absent[-800:]

    # v1 then v2: each apply must bump BOTH the state file and the var.
    build(guest, "ota1", "--security-version 1")
    staged = call(guest, "update.stage", "/work/ota1.tar")
    assert "staged.ota" in staged, staged[-1200:]
    applied = guest.run(
        "harnessctl system-call updated update.apply '{}'", timeout=180
    )
    assert "applied" in applied and "/dev/vda3" in applied, applied[-1500:]

    build(guest, "ota2", "--security-version 2 --version 1.14.0")
    staged = call(guest, "update.stage", "/work/ota2.tar")
    assert "staged.ota" in staged, staged[-1200:]
    applied = guest.run(
        "harnessctl system-call updated update.apply '{}'", timeout=180
    )
    assert "applied" in applied and "/dev/vda3" in applied, applied[-1500:]

    # State counter = 2.
    counter = guest.run("cat /var/lib/harness/update/security_version", timeout=30)
    assert "2" in counter.split("security_version")[-1], counter[-500:]

    # Full 8-byte dump: attrs 0x07 LE + u32 LE 2. Do NOT use od -j: efivarfs
    # has no llseek handler, so skipping bytes silently reads from offset 0.
    var = guest.run(f"od -An -tu1 {VAR}", timeout=30)
    # Serial output carries CR and ends with the shell prompt; keep only the
    # all-digit dump lines (last one) instead of the raw last line.
    dump = [
        l for l in var.replace("\r", "").splitlines()
        if l.split() and all(t.isdigit() for t in l.split())
    ]
    assert dump and dump[-1].split() == ["7", "0", "0", "0", "2", "0", "0", "0"], var[-800:]
    status = guest.run(
        "harnessctl system-call updated update.status '{}'", timeout=60
    )
    assert '"security_version":2' in status, status[-1200:]

    # Simulate a state-partition wipe: the counter file is gone entirely.
    wiped = guest.run(
        "rm -rf /var/lib/harness/update && "
        "test ! -f /var/lib/harness/update/security_version && "
        'echo WIPE""-OK',
        timeout=60,
    )
    assert "WIPE-OK" in wiped, wiped[-800:]
    guest.poweroff()
    guest.close()
    GUEST = None


def boot2():
    global GUEST
    # Boot 1 applied a zero-payload OTA into slot B, so the pending
    # ota-request points at a deliberately broken slot. Let two short boots
    # fail there (same mechanism as ota_rollback.py): the attempt counter in
    # persistent NVRAM then flips the boot manager back to healthy slot A.
    for attempt in (1, 2):
        broken = Guest(slot="a", boot_timeout=45, env=ENV)
        try:
            try:
                broken.wait_prompt(timeout=45)
                raise AssertionError(
                    f"broken slot B unexpectedly booted on attempt {attempt}"
                )
            except GuestError:
                pass
        finally:
            broken.close()
        time.sleep(1)

    guest = Guest(slot="a", boot_timeout=300, env=ENV)
    GUEST = guest
    guest.wait_prompt(timeout=300)
    wait_health(guest)
    cmdline = guest.run("cat /proc/cmdline", timeout=30)
    assert "root=/dev/vda2" in cmdline, cmdline[-800:]

    # State counter still absent; the UEFI variable survived the reboot.
    absent = guest.run(
        "test ! -f /var/lib/harness/update/security_version && echo STATE""-GONE",
        timeout=30,
    )
    assert "STATE-GONE" in absent, absent[-800:]
    var = guest.run(f"od -An -tu1 {VAR}", timeout=30)
    dump = [
        l for l in var.replace("\r", "").splitlines()
        if l.split() and all(t.isdigit() for t in l.split())
    ]
    assert dump and dump[-1].split() == ["7", "0", "0", "0", "2", "0", "0", "0"], var[-800:]
    status = guest.run(
        "harnessctl system-call updated update.status '{}'", timeout=60
    )
    assert '"security_version":2' in status, status[-1200:]

    prepared = guest.run(
        "rm -rf /work/ota* && mkdir -p /work && "
        "head -c 8388608 /dev/zero > /work/ota-payload && "
        f"harnessctl ota pubkey --seed {SEED} > /etc/harness/trust/update.pub "
        '&& echo PREP""-OK',
        timeout=120,
    )
    assert "PREP-OK" in prepared, prepared[-1200:]

    # Downgrade to v1 must be rejected from NVRAM alone, on both paths.
    build(guest, "ota1", "--security-version 1")
    rejected = call(guest, "update.verify", "/work/ota1.tar")
    assert "security_version 1 < current 2" in rejected, rejected[-1200:]
    rejected = call(guest, "update.stage", "/work/ota1.tar")
    assert "security_version 1 < current 2" in rejected, rejected[-1200:]
    direct = guest.run(
        "/usr/lib/harness/update-apply --tar /work/ota1.tar", timeout=120
    )
    assert "security_version 1 < current 2" in direct, direct[-1200:]

    # Equal version still verifies (counter is a floor, not a strict bump).
    build(guest, "ota2b", "--security-version 2 --version 1.14.1")
    ok = call(guest, "update.verify", "/work/ota2b.tar")
    assert '"security_version":2' in ok and "error" not in ok, ok[-1200:]

    rollback = guest.run(
        "harnessctl system-call updated update.rollback '{}'", timeout=60
    )
    assert "rollback" in rollback and "error" not in rollback, rollback[-1000:]
    print(
        "ota.uefi-counter: PASS (state wiped, NVRAM counter kept v2, "
        "v1 rejected on both paths, equal version accepted)"
    )
    guest.poweroff()


def main():
    # Fresh NVRAM so the gate is self-contained regardless of gate order.
    try:
        os.remove(NVRAM)
    except FileNotFoundError:
        pass
    boot1()
    boot2()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"ota.uefi-counter: FAIL: {error}", file=sys.stderr)
        if GUEST is not None:
            print(f"--- guest tail ---\n{GUEST.tail()}", file=sys.stderr)
        sys.exit(1)
    finally:
        if GUEST is not None:
            GUEST.close()