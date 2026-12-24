#!/usr/bin/env python3
"""Stage 2 M3/M4: damaged state and missing model must not boot-loop; the
system still reaches a shell and reports degraded diagnostics."""
import os
import subprocess
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402

INSTALLER = "build/arm64-installer/aarch64-unknown-linux-gnu/release/harness-install"
IMAGE = os.environ.get("ARM64_BUILD_IMAGE", "harnessos-build-arm64")
MIB = 1024 * 1024


def zero(path, offset_mb, size_mb):
    with open(path, "r+b") as handle:
        handle.seek(offset_mb * MIB)
        handle.write(b"\0" * (size_mb * MIB))


def main():
    os.environ["HARNESSOS_ARCH"] = "arm64"
    target = os.path.join(REPO, "image", "out-arm64", f"harness-degraded-{os.getpid()}.img")
    try:
        subprocess.run(["truncate", "-s", "8G", target], check=True)
        rel = os.path.relpath(target, REPO)
        subprocess.run(
            [
                "docker", "run", "--rm", "--platform", "linux/arm64",
                "-v", f"{REPO}:/work", "-w", "/work", IMAGE,
                INSTALLER, "--target", f"/work/{rel}",
                "--artifacts", "/work/image/out-arm64",
                "--yes", "--force",
            ],
            check=True,
            cwd=REPO,
            stdout=subprocess.DEVNULL,
        )
        # Default installer layout: ESP 64M, slots 2x256M, state 128M, model 512M+.
        # Destroy the state superblock (p4) and the model superblock (p5).
        zero(target, 1 + 64 + 256 + 256, 4)
        zero(target, 1 + 64 + 256 + 256 + 128, 4)

        guest = Guest(slot="a", env={"HARNESSOS_DISK": target}, boot_timeout=600)
        try:
            guest.wait_prompt(timeout=600)
            output = guest.output
            assert "state layer" in output, output[-2000:]
            assert "model layer" in output, output[-2000:]
            health = guest.run("harnessctl health", timeout=120)
            assert "overall: degraded" in health, health[-1000:]
            shell = guest.run("echo still-alive", timeout=30)
            assert "still-alive" in shell, shell[-400:]
            print("degraded_arm64: PASS (damaged state/model -> shell + degraded diagnostics)")
        finally:
            try:
                guest.poweroff()
            except GuestError:
                guest.kill()
            guest.close()
    finally:
        try:
            os.unlink(target)
        except OSError:
            pass


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, subprocess.CalledProcessError) as error:
        print(f"degraded_arm64: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
