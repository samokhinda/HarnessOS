#!/usr/bin/env python3
"""Stage 2 M3: installed ARM64 disk first login shows tutorial and tools work."""
import os
import subprocess
import sys
import tempfile
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402

INSTALLER = "build/arm64-installer/aarch64-unknown-linux-gnu/release/harness-install"
IMAGE = os.environ.get("ARM64_BUILD_IMAGE", "harnessos-build-arm64")


def main():
    os.environ["HARNESSOS_ARCH"] = "arm64"
    target = tempfile.mktemp(
        prefix="harness-firstboot-arm64-", suffix=".img",
        dir=os.path.join(REPO, "image", "out-arm64"),
    )
    rel = os.path.relpath(target, REPO)
    try:
        subprocess.run(["truncate", "-s", "8G", target], check=True)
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
        guest = Guest(slot="a", env={"HARNESSOS_DISK": target}, boot_timeout=900)
        try:
            guest.wait_prompt(timeout=900)
            assert "HarnessOS — AIOS research prototype" not in guest.output, (
                "automatic tutorial is still printed at login: "
                + guest.output[-800:]
            )
            text = guest.run("harnessctl tutorial", timeout=120)
            for marker in ["HarnessOS",
                           "harnessctl health", "harnessctl ask --stream",
                           "harnessctl tool-call calc", "llm unlock"]:
                assert marker in text, f"tutorial missing {marker!r}: {text[-800:]}"
            for _ in range(60):
                health = guest.run("harnessctl health", timeout=240)
                if "overall: ok" in health:
                    break
                time.sleep(2)
            else:
                raise GuestError("health did not become ok")
            calc = guest.run("harnessctl tool-call calc '{\"expression\":\"17*23\"}'", timeout=60)
            assert "391" in calc, calc
            for command, marker in [
                ("uname -a", "Linux"),
                ("whoami", "root"),
                ("uptime", "up"),
                ("cat /work/ok.txt", "hello from HarnessOS"),
                ("harnessctl slot status", "boot_success"),
            ]:
                output = guest.run(command, timeout=60)
                assert marker in output, f"{command!r} missing {marker!r}: {output[-500:]}"
            print("firstboot_arm64: PASS (manual tutorial, health, calc, uname/whoami/uptime, work, slot)", flush=True)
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
        print(f"firstboot_arm64: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
