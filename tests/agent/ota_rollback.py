#!/usr/bin/env python3
"""Failed-boot rollback gate: apply broken B, two failed boots, boot A."""
import os
import re
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402

NVRAM = os.path.join(REPO, "image", "out", "OVMF_VARS.persist")

SEED = "22" * 32


def main():
    try:
        os.remove(NVRAM)
    except FileNotFoundError:
        pass
    env = {"HARNESSOS_NVRAM_PERSIST": "1"}
    guest = Guest(slot="a", boot_timeout=300, env=env)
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
        assert "ota package" in built, built[-1000:]
        guest.run(
            "harnessctl system-call updated update.stage '{\"path\":\"/work/ota.tar\"}'",
            timeout=120,
        )
        applied = guest.run(
            "harnessctl system-call updated update.apply '{}'", timeout=180
        )
        assert "applied" in applied, applied[-1200:]
        guest.poweroff()
    finally:
        guest.close()

    # Boot 1 and 2 target broken slot B; boot 3 must have flipped to A.
    for attempt in (1, 2):
        broken = Guest(slot="a", boot_timeout=45, env=env)
        try:
            try:
                broken.wait_prompt(timeout=45)
                raise AssertionError(f"broken slot B unexpectedly booted on attempt {attempt}")
            except GuestError:
                pass
        finally:
            broken.close()
        time.sleep(1)

    recovered = Guest(slot="a", boot_timeout=300, env=env)
    try:
        recovered.wait_prompt(timeout=300)
        cmdline = recovered.run("cat /proc/cmdline", timeout=30)
        assert "root=/dev/vda2" in cmdline, cmdline[-800:]
        for _ in range(60):
            health = recovered.run("harnessctl health", timeout=120)
            if "overall: ok" in health:
                break
            time.sleep(3)
        else:
            raise AssertionError(f"health not ok after rollback: {health[-600:]}")
        print("ota.rollback: PASS (broken B -> 2 failures -> slot A)")
        recovered.poweroff()
    finally:
        recovered.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"ota.rollback: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
