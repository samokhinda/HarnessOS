#!/usr/bin/env python3
"""OTA v1 gate: signed tar manifest + payload verify/stage."""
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
            "mkdir -p /work && printf 'rootfs-payload\n' > /work/ota-payload && "
            f"harnessctl ota pubkey --seed {SEED} > /etc/harness/trust/update.pub",
            timeout=60,
        )
        built = guest.run(
            f"harnessctl ota build /work/ota-payload /work/ota --seed {SEED}",
            timeout=60,
        )
        assert "ota package" in built, built[-1200:]
        verified = guest.run(
            "harnessctl system-call updated update.verify '{\"path\":\"/work/ota.tar\"}'",
            timeout=60,
        )
        assert "security_version" in verified and "1.13.0" in verified, verified[-1500:]
        staged = guest.run(
            "harnessctl system-call updated update.stage '{\"path\":\"/work/ota.tar\"}'",
            timeout=60,
        )
        assert "staged.ota" in staged, staged[-1500:]
        print("ota: PASS (signed manifest/payload verify + stage)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"ota: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
