#!/usr/bin/env python3
"""Gate: built-in T2 app-manager, app verify/pack/install/remove, quota."""
import os
import shutil
import sys
import tempfile
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402


def main():
    src = os.path.join(REPO, "image", "out")
    copies = {}
    for name in ("models.img", "harnessos.img", "state.img"):
        source = os.path.join(src, name)
        if not os.path.exists(source):
            raise GuestError(f"missing artifact: {source}")
        copies[name] = tempfile.mktemp(prefix="harness-appmgr-" + name + "-", suffix=".img")
        shutil.copyfile(source, copies[name])
    guest = Guest(
        slot="a",
        boot_timeout=360,
        env={
            "HARNESSOS_MODEL_IMG": copies["models.img"],
            "HARNESSOS_DISK": copies["harnessos.img"],
            "HARNESSOS_STATE_IMG": copies["state.img"],
        },
    )

    def run(cmd, timeout=180):
        out = guest.run(cmd, timeout=timeout)
        return out

    try:
        guest.wait_prompt(timeout=360)
        for _ in range(150):
            health = run("harnessctl health", 60)
            if "overall: ok" in health:
                break
            time.sleep(2)
        else:
            raise GuestError(f"health did not become ok: {health[-600:]}")

        catalog = run("harnessctl agent catalog", 60)
        assert "app-manager" in catalog, catalog[-1500:]
        assert '"trust": "T2"' in catalog or "T2" in catalog, catalog[-1500:]
        assert '"exposure": "user"' in catalog or "user" in catalog, catalog[-1500:]
        verified = run("harnessctl app verify a-app-manager", 60)
        assert '"manage_apps": true' in verified, verified[-1500:]
        assert '"app.verify"' in verified and '"app.pack"' in verified, verified[-1500:]
        assert '"app.list"' in verified and '"app.search"' in verified and '"app.show"' in verified, verified[-1500:]

        run(
            "harnessctl agent new demo-app --goal 'Read a demo file under /work' "
            "--tools fs.read --lifecycle persistent --out /work/demo-app.json && "
            "harnessctl agent create /work/demo-app.json",
            120,
        )
        v = run("harnessctl app verify a-demo-app", 60)
        assert '"name": "demo-app"' in v, v[-1500:]
        packed = run("harnessctl app pack a-demo-app --format local", 120)
        assert '"format": "local"' in packed, packed[-1500:]
        portable = run("harnessctl app pack a-demo-app --format portable", 120)
        assert '"format": "portable"' in portable, portable[-1500:]
        # remove then reinstall from the local bundle
        run("harnessctl app remove a-demo-app", 120)
        installed = run("harnessctl app install /work/apps/demo-app-1.0.0", 120)
        assert '"installed": true' in installed, installed[-1500:]
        # v2 is installed only to produce a second local bundle; then update to
        # v1, update to v2 and roll back to v1 to exercise history.
        run(
            "harnessctl agent new demo-app --version 1.0.1 "
            "--goal 'Read a demo file under /work (v2)' --tools fs.read "
            "--lifecycle persistent --out /work/demo-app-v2.json && "
            "harnessctl agent create /work/demo-app-v2.json && "
            "harnessctl app pack a-demo-app --format local >/dev/null",
            120,
        )
        back = run("harnessctl app update /work/apps/demo-app-1.0.0", 120)
        assert '"version": "1.0.0"' in back, back[-1500:]
        forward = run("harnessctl app update /work/apps/demo-app-1.0.1", 120)
        assert '"version": "1.0.1"' in forward, forward[-1500:]
        rolled = run("harnessctl app rollback a-demo-app", 120)
        assert '"version": "1.0.0"' in rolled, rolled[-1500:]
        promoted = run("harnessctl app promote a-demo-app", 120)
        assert '"exposure": "user"' in promoted, promoted[-1500:]
        protected = run("harnessctl app remove a-app-manager 2>&1 || true", 60)
        assert "protected" in protected, protected[-800:]
        # Package catalog: place a signed OCI-layout directory into the
        # trusted package store, list/search/show it, install by name, remove.
        oci_pub = "d04ab232742bb4ab3a1368bd4615e4e6d0224ab71a016baf8520a332c9778737"
        run(
            "mkdir -p /work/pkg/rootfs/bin /etc/harness/trust && "
            "echo payload >/work/pkg/rootfs/bin/payload && "
            f"echo {oci_pub} >/etc/harness/trust/oci.pub && "
            "harnessctl agent package /usr/share/harness/demo-user.json "
            "/work/pkg/rootfs /work/pkg/out --seed " + "11" * 32,
            120,
        )
        run("mkdir -p /var/lib/harness/packages && rm -rf /var/lib/harness/packages/demo-user.oci && cp -a /work/pkg/out /var/lib/harness/packages/demo-user.oci", 60)
        listing = run("harnessctl app list", 60)
        assert "demo-user" in listing and '"valid": true' in listing, listing[-1500:]
        search = run("harnessctl app search demo", 60)
        assert "demo-user" in search, search[-1000:]
        show = run("harnessctl app show demo-user", 60)
        assert '"package"' in show and "demo-user" in show, show[-1000:]
        verified_pkg = run("harnessctl app verify demo-user", 60)
        assert '"name": "demo-user"' in verified_pkg, verified_pkg[-1000:]
        pkg_installed = run("harnessctl app install demo-user.oci", 120)
        assert '"name": "demo-user"' in pkg_installed, pkg_installed[-1200:]
        pkg_updated = run("harnessctl app update demo-user.oci", 120)
        assert '"name": "demo-user"' in pkg_updated, pkg_updated[-1200:]
        pkg_rolled = run("harnessctl app rollback a-demo-user", 120)
        assert '"rolled_back": true' in pkg_rolled, pkg_rolled[-1200:]
        updates = run("harnessctl app check-updates", 60)
        assert '"updates"' in updates, updates[-600:]
        run("harnessctl app remove a-demo-user", 120)
        print("app_manager: PASS (T2 manager seeded, verify/pack/install/update/rollback/promote/remove)")
        guest.poweroff()
    finally:
        guest.close()
        for path in copies.values():
            try:
                os.remove(path)
            except OSError:
                pass


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"app_manager: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
