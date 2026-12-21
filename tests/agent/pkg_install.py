#!/usr/bin/env python3
"""P1 gate: signed OCI package install + pkg.list."""
import os
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402

SEED = "11" * 32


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
            "rm -rf /work/pkg && mkdir -p /work/pkg/rootfs/bin /work/pkg/out && "
            "printf 'fixture\\n' > /work/pkg/rootfs/bin/README",
            timeout=60,
        )
        manifest = guest.run(
            "harnessctl agent manifest worker-coder > /work/pkg/manifest.json && echo ok",
            timeout=60,
        )
        assert "ok" in manifest, manifest[-800:]
        pubkey = guest.run(
            f"harnessctl agent pubkey --seed {SEED} > /etc/harness/trust/oci.pub && echo ok",
            timeout=60,
        )
        assert "ok" in pubkey, pubkey[-800:]
        built = guest.run(
            "harnessctl agent package /work/pkg/manifest.json /work/pkg/rootfs /work/pkg/out "
            f"--seed {SEED}",
            timeout=120,
        )
        assert "package:" in built, built[-1200:]
        installed = guest.run(
            "harnessctl agent install oci:/work/pkg/out", timeout=180
        )
        assert "agent installed" in installed, installed[-1200:]
        listing = guest.run("harnessctl tool-call pkg.list '{}'", timeout=60)
        assert "worker-coder" in listing, listing[-1200:]
        print("pkg.install: PASS (signed OCI package verified and installed)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"pkg.install: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
