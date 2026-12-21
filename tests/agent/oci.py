#!/usr/bin/env python3
"""P1 OCI gate: package, signed install, tamper reject, update/rollback."""
import os
import re
import shutil
import sys
import tempfile
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402

SEED = "11" * 32
PUB = "d04ab232742bb4ab3a1368bd4615e4e6d0224ab71a016baf8520a332c9778737"


def main():
    paths = {
        "model": tempfile.mktemp(prefix="harness-oci-model-", suffix=".img"),
        "disk": tempfile.mktemp(prefix="harness-oci-disk-", suffix=".img"),
        "state": tempfile.mktemp(prefix="harness-oci-state-", suffix=".img"),
    }
    for key, source in [
        ("model", "models.img"),
        ("disk", "harnessos.img"),
        ("state", "state.img"),
    ]:
        src = os.path.join(REPO, "image", "out", source)
        if os.path.exists(src):
            shutil.copyfile(src, paths[key])
    guest = Guest(
        slot="a",
        boot_timeout=300,
        env={
            "HARNESSOS_MODEL_IMG": paths["model"],
            "HARNESSOS_DISK": paths["disk"],
            "HARNESSOS_STATE_IMG": paths["state"],
        },
    )
    try:
        guest.wait_prompt(timeout=300)
        for _ in range(60):
            if "a-assistant" in guest.run("harnessctl agent list", timeout=30):
                break
            time.sleep(2)
        else:
            raise GuestError("assistant missing")

        guest.run("mkdir -p /tmp/oci-root/bin /etc/harness/trust", timeout=30)
        guest.run("echo payload >/tmp/oci-root/bin/payload", timeout=30)
        guest.run(f"echo {PUB} >/etc/harness/trust/oci.pub", timeout=30)
        packaged = guest.run(
            "harnessctl agent package /usr/share/harness/demo-user.json "
            f"/tmp/oci-root /tmp/oci-pkg --seed {SEED}",
            timeout=120,
        )
        assert "package:" in packaged, packaged[-1200:]
        assert "sha256:" in packaged, packaged[-1200:]
        guest.run("cp -a /tmp/oci-pkg /tmp/oci-bad", timeout=30)
        guest.run("printf ' ' >>/tmp/oci-bad/index.json", timeout=30)

        installed = guest.run("harnessctl agent install oci:/tmp/oci-pkg", timeout=300)
        assert "a-demo-user" in installed, installed[-1200:]
        catalog = guest.run("harnessctl agent catalog", timeout=60)
        assert "demo-user" in catalog, catalog[-1200:]
        assert "1.0.0" in catalog, catalog[-1200:]

        rejected = guest.run("harnessctl agent install oci:/tmp/oci-bad", timeout=120)
        assert "signature" in rejected.lower() or "digest" in rejected.lower(), rejected[-1200:]

        updated = guest.run("harnessctl agent update oci:/tmp/oci-pkg", timeout=300)
        assert "a-demo-user" in updated, updated[-1200:]
        rolled = guest.run("harnessctl agent rollback a-demo-user", timeout=300)
        assert "a-demo-user" in rolled, rolled[-1200:]
        print("oci: PASS (package, signed install, tamper reject, update/rollback)")
        guest.poweroff()
    finally:
        guest.close()
        for path in paths.values():
            if os.path.exists(path):
                os.unlink(path)


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, ValueError) as error:
        print(f"oci: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
