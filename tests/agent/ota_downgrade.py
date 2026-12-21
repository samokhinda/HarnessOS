#!/usr/bin/env python3
"""OTA anti-rollback gate: security_version cannot go backwards.

Single boot, small zero payload (same pattern as ota_apply.py): the counter
is written to the state partition at apply time, so no reboot is needed to
observe it. The gate ends with update.rollback so the ESP ota-request never
points at the (deliberately trashed) inactive slot for the next gate.

After applying security_version=2:
  - verify/stage of a v1 package must be rejected by system-agent;
  - direct update-apply --tar (bypassing system-agent) must be rejected too;
  - a manifest with security_version stripped (re-signed) must fail closed;
  - a v2 package must still verify.
"""
import os
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402

SEED = "22" * 32
GUEST = None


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


def main():
    global GUEST
    guest = Guest(slot="a", boot_timeout=300)
    GUEST = guest
    guest.wait_prompt(timeout=300)
    for _ in range(90):
        health = guest.run("harnessctl health", timeout=120)
        if "overall: ok" in health:
            break
        time.sleep(3)
    else:
        raise GuestError(f"health did not become ok: {health[-600:]}")

    # Markers are echoed with quotes (PREP""-OK): the runner returns the
    # command echo too, and a bare substring would match the echoed command
    # even when the step failed. Only the real output has the bare marker.
    prepared = guest.run(
        "rm -rf /work/ota* /var/lib/harness/update/security_version && mkdir -p /work && "
        "head -c 8388608 /dev/zero > /work/ota-payload && "
        f"harnessctl ota pubkey --seed {SEED} > /etc/harness/trust/update.pub "
        '&& echo PREP""-OK',
        timeout=120,
    )
    assert "PREP-OK" in prepared, prepared[-1200:]

    # v1: stage + apply. The counter is persisted on state at apply time.
    build(guest, "ota1", "--security-version 1")
    staged = call(guest, "update.stage", "/work/ota1.tar")
    assert "staged.ota" in staged, staged[-1200:]
    applied = guest.run(
        "harnessctl system-call updated update.apply '{}'", timeout=180
    )
    assert "applied" in applied and "/dev/vda3" in applied, applied[-1500:]
    counter = guest.run("cat /var/lib/harness/update/security_version", timeout=30)
    assert "1" in counter.split("security_version")[-1], counter[-500:]

    # v2: stage + apply (same inactive slot; the point is the counter bump).
    build(guest, "ota2", "--security-version 2 --version 1.14.0")
    staged = call(guest, "update.stage", "/work/ota2.tar")
    assert "staged.ota" in staged, staged[-1200:]
    applied = guest.run(
        "harnessctl system-call updated update.apply '{}'", timeout=180
    )
    assert "applied" in applied and "/dev/vda3" in applied, applied[-1500:]
    status = guest.run(
        "harnessctl system-call updated update.status '{}'", timeout=60
    )
    assert '"security_version":2' in status, status[-1200:]

    # Downgrade to v1 must be rejected on both verify paths.
    rejected = call(guest, "update.verify", "/work/ota1.tar")
    assert "security_version 1 < current 2" in rejected, rejected[-1200:]
    rejected = call(guest, "update.stage", "/work/ota1.tar")
    assert "security_version 1 < current 2" in rejected, rejected[-1200:]
    direct = guest.run(
        "/usr/lib/harness/update-apply --tar /work/ota1.tar", timeout=120
    )
    assert "security_version 1 < current 2" in direct, direct[-1200:]

    # Missing security_version (re-signed) must fail closed, not default 0.
    rebuilt = guest.run(
        "rm -rf /work/otanone /work/otanone.tar && mkdir -p /work/otanone && "
        "tar -xf /work/ota2.tar -C /work/otanone && "
        "sed 's/\"security_version\":[0-9]*,//' /work/otanone/manifest.json "
        "> /work/otanone/m2.json && "
        "mv /work/otanone/m2.json /work/otanone/manifest.json && "
        f"harnessctl ota sign /work/otanone/manifest.json --seed {SEED} "
        "> /work/otanone/manifest.sig && "
        "tar -cf /work/otanone.tar -C /work/otanone "
        'manifest.json manifest.sig payload && echo REPACK""-OK',
        timeout=180,
    )
    assert "REPACK-OK" in rebuilt, rebuilt[-1500:]
    rejected = call(guest, "update.verify", "/work/otanone.tar")
    assert "no valid security_version" in rejected, rejected[-1200:]
    direct = guest.run(
        "/usr/lib/harness/update-apply --tar /work/otanone.tar", timeout=120
    )
    assert "no valid security_version" in direct, direct[-1200:]

    # Same version (2) is still accepted.
    build(guest, "ota2b", "--security-version 2 --version 1.14.1")
    ok = call(guest, "update.verify", "/work/ota2b.tar")
    assert '"security_version":2' in ok and "error" not in ok, ok[-1200:]

    # Point ota-request back at the current slot: the inactive slot now holds
    # a zero payload and must not be booted by the next gate.
    rollback = guest.run(
        "harnessctl system-call updated update.rollback '{}'", timeout=60
    )
    assert "rollback" in rollback and "error" not in rollback, rollback[-1000:]
    print(
        "ota.downgrade: PASS (counter persisted, v1 rejected on both paths, "
        "missing field fails closed, equal version accepted)"
    )
    guest.poweroff()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"ota.downgrade: FAIL: {error}", file=sys.stderr)
        if GUEST is not None:
            print(f"--- guest tail ---\n{GUEST.tail()}", file=sys.stderr)
        sys.exit(1)
    finally:
        if GUEST is not None:
            GUEST.close()