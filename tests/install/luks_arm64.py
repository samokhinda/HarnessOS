#!/usr/bin/env python3
"""Stage 2 M4: installed disk with prebuilt LUKS2 state. Without the fw_cfg
key the system still reaches a shell with a clear diagnostic; with the key it
unlocks and mounts the encrypted state."""
import os
import subprocess
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402

INSTALLER = "build/arm64-installer/aarch64-unknown-linux-gnu/release/harness-install"
IMAGE = os.environ.get("ARM64_BUILD_IMAGE", "harnessos-build-arm64")
LUKS = os.path.join(REPO, "image", "out-arm64", "state.luks")
KEY = os.path.join(REPO, "image", "out-arm64", "state.luks.key")


def main():
    os.environ["HARNESSOS_ARCH"] = "arm64"
    if not os.path.isfile(LUKS) or not os.path.isfile(KEY):
        raise GuestError(f"missing LUKS state artifacts ({LUKS}, {KEY})")
    target = os.path.join(REPO, "image", "out-arm64", f"harness-luks-{os.getpid()}.img")
    backup = KEY + ".locktest"
    try:
        subprocess.run(["truncate", "-s", "8G", target], check=True)
        rel = os.path.relpath(target, REPO)
        subprocess.run(
            [
                "docker", "run", "--rm", "--platform", "linux/arm64",
                "-v", f"{REPO}:/work", "-w", "/work", IMAGE,
                INSTALLER, "--target", f"/work/{rel}",
                "--artifacts", "/work/image/out-arm64",
                "--state-luks-image", "/work/image/out-arm64/state.luks",
                "--yes", "--force",
            ],
            check=True,
            cwd=REPO,
            stdout=subprocess.DEVNULL,
        )

        # Boot without the key: clear diagnostic, no boot loop.
        os.rename(KEY, backup)
        try:
            guest = Guest(slot="a", env={"HARNESSOS_DISK": target}, boot_timeout=600)
            try:
                guest.wait_prompt(timeout=600)
                output = guest.output
                assert "no state key was provided" in output, output[-2000:]
                print("luks_arm64: missing key diagnostic ok", flush=True)
            finally:
                try:
                    guest.poweroff()
                except GuestError:
                    guest.kill()
                guest.close()
        finally:
            os.rename(backup, KEY)

        # Boot with the key: unlock and mount the encrypted state.
        guest = Guest(slot="a", env={"HARNESSOS_DISK": target}, boot_timeout=600)
        try:
            guest.wait_prompt(timeout=600)
            output = guest.output
            assert "unlocked (LUKS)" in output, output[-2000:]
            mounts = guest.run("cat /proc/mounts", timeout=30)
            assert "harness-state" in mounts, mounts[-1000:]
            for _ in range(90):
                health = guest.run("harnessctl health", timeout=180)
                if "overall: ok" in health:
                    break
                time.sleep(3)
            else:
                raise GuestError(f"health did not become ok: {health[-600:]}")
            print("luks_arm64: PASS (installed LUKS state unlocks with key)")
        finally:
            try:
                guest.poweroff()
            except GuestError:
                guest.kill()
            guest.close()
    finally:
        if os.path.exists(backup) and not os.path.exists(KEY):
            os.rename(backup, KEY)
        try:
            os.unlink(target)
        except OSError:
            pass


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, subprocess.CalledProcessError) as error:
        print(f"luks_arm64: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
