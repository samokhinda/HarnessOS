#!/usr/bin/env python3
"""OTA key-rotation gate: key_id selects the trust key from an allowlist.

Single boot, small zero payload (same pattern as ota_apply.py). The gate
ends with update.rollback so the ESP ota-request never points at the
(deliberately trashed) inactive slot for the next gate.

  - key_id=update-next with no update-next.pub installed -> rejected;
  - after installing update-next.pub -> new-key package verifies and applies;
  - new key signing a key_id=update package -> signature rejected;
  - old key still works while update.pub is present;
  - unknown key_id -> rejected even when signed by a trusted key.
"""
import os
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402

SEED_OLD = "22" * 32
SEED_NEW = "33" * 32
GUEST = None


def build(guest, out, seed, extra=""):
    built = guest.run(
        f"harnessctl ota build /work/ota-payload /work/{out} "
        f"--seed {seed} --compression none {extra}",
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
    # command echo too, so a bare substring would match the echoed command.
    # The state partition survives slot rebuilds: reset the anti-rollback
    # counter so a previous gate's security_version=2 does not mask rotation.
    prepared = guest.run(
        "rm -rf /work/ota* /etc/harness/trust/update-next.pub "
        "/var/lib/harness/update/security_version && mkdir -p /work && "
        "head -c 8388608 /dev/zero > /work/ota-payload && "
        f"harnessctl ota pubkey --seed {SEED_OLD} > /etc/harness/trust/update.pub "
        '&& echo PREP""-OK',
        timeout=120,
    )
    assert "PREP-OK" in prepared, prepared[-1200:]

    # New-key package before rotation window: no update-next.pub -> reject.
    build(guest, "otanext", SEED_NEW, "--key-id update-next --version 1.14.0")
    rejected = call(guest, "update.verify", "/work/otanext.tar")
    assert "update trust key update-next" in rejected, rejected[-1200:]
    direct = guest.run(
        "/usr/lib/harness/update-apply --tar /work/otanext.tar", timeout=120
    )
    assert "update trust key update-next" in direct, direct[-1200:]

    # Open the rotation window: install update-next.pub.
    guest.run(
        f"harnessctl ota pubkey --seed {SEED_NEW} "
        "> /etc/harness/trust/update-next.pub",
        timeout=60,
    )
    ok = call(guest, "update.verify", "/work/otanext.tar")
    assert '"key_id":"update-next"' in ok and "error" not in ok, ok[-1200:]
    staged = call(guest, "update.stage", "/work/otanext.tar")
    assert "staged.ota" in staged, staged[-1200:]
    applied = guest.run(
        "harnessctl system-call updated update.apply '{}'", timeout=180
    )
    assert "applied" in applied and "/dev/vda3" in applied, applied[-1500:]

    # New key must NOT be trusted for key_id=update.
    build(guest, "otamix", SEED_NEW, "--key-id update")
    rejected = call(guest, "update.verify", "/work/otamix.tar")
    assert "signature rejected" in rejected, rejected[-1200:]
    direct = guest.run(
        "/usr/lib/harness/update-apply --tar /work/otamix.tar", timeout=120
    )
    assert "signature rejected" in direct, direct[-1200:]

    # Old key still trusted while update.pub exists.
    build(guest, "otaold", SEED_OLD)
    ok = call(guest, "update.verify", "/work/otaold.tar")
    assert '"key_id":"update"' in ok and "error" not in ok, ok[-1200:]

    # Unknown key_id -> reject on both paths (signature is valid).
    rebuilt = guest.run(
        "rm -rf /work/otabad /work/otabad.tar && mkdir -p /work/otabad && "
        "tar -xf /work/otaold.tar -C /work/otabad && "
        "sed 's/\"key_id\":\"update\"/\"key_id\":\"evil\"/' "
        "/work/otabad/manifest.json > /work/otabad/m2.json && "
        "mv /work/otabad/m2.json /work/otabad/manifest.json && "
        f"harnessctl ota sign /work/otabad/manifest.json --seed {SEED_OLD} "
        "> /work/otabad/manifest.sig && "
        "tar -cf /work/otabad.tar -C /work/otabad "
        'manifest.json manifest.sig payload && echo REPACK""-OK',
        timeout=180,
    )
    assert "REPACK-OK" in rebuilt, rebuilt[-1500:]
    rejected = call(guest, "update.verify", "/work/otabad.tar")
    assert "unknown key_id" in rejected, rejected[-1200:]
    direct = guest.run(
        "/usr/lib/harness/update-apply --tar /work/otabad.tar", timeout=120
    )
    assert "unknown key_id" in direct, direct[-1200:]

    # Point ota-request back at the current slot: the inactive slot now holds
    # a zero payload and must not be booted by the next gate.
    rollback = guest.run(
        "harnessctl system-call updated update.rollback '{}'", timeout=60
    )
    assert "rollback" in rollback and "error" not in rollback, rollback[-1000:]
    print(
        "ota.rotation: PASS (next key gated by file, cross-key rejected, "
        "old key works, unknown key_id rejected)"
    )
    guest.poweroff()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"ota.rotation: FAIL: {error}", file=sys.stderr)
        if GUEST is not None:
            print(f"--- guest tail ---\n{GUEST.tail()}", file=sys.stderr)
        sys.exit(1)
    finally:
        if GUEST is not None:
            GUEST.close()