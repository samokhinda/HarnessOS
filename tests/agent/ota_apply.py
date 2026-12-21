#!/usr/bin/env python3
"""OTA apply gate: signed artifact staged and written to inactive slot."""
import os
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402

SEED = "22" * 32


def main():
    guest = Guest(slot="a", boot_timeout=300)
    try:
        guest.wait_prompt(timeout=300)
        for _ in range(90):
            health = guest.run("harnessctl health", timeout=120)
            if "overall: ok" in health:
                break
            time.sleep(3)
        else:
            raise GuestError(f"health did not become ok: {health[-600:]}")
        guest.run(
            "rm -rf /work/ota /work/ota.tar /work/ota-payload && "
            "head -c 8388608 /dev/zero > /work/ota-payload && "
            f"harnessctl ota pubkey --seed {SEED} > /etc/harness/trust/update.pub",
            timeout=60,
        )
        built = guest.run(
            f"harnessctl ota build /work/ota-payload /work/ota --seed {SEED} --compression none",
            timeout=120,
        )
        assert "ota package" in built, built[-1200:]
        staged = guest.run(
            "harnessctl system-call updated update.stage '{\"path\":\"/work/ota.tar\"}'",
            timeout=120,
        )
        assert "staged.ota" in staged, staged[-1200:]
        applied = guest.run(
            "harnessctl system-call updated update.apply '{}'", timeout=180
        )
        assert "applied" in applied and "/dev/vda3" in applied, applied[-1500:]
        rollback = guest.run(
            "harnessctl system-call updated update.rollback '{}'", timeout=60
        )
        assert "rollback" in rollback and "error" not in rollback, rollback[-1000:]
        print("ota.apply: PASS (signed stage -> inactive slot -> rollback schedule)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"ota.apply: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
