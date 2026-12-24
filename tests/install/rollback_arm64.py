#!/usr/bin/env python3
"""Stage 2 M4: installed ARM64 disk survives OTA apply, two failed boots,
rollback to slot A, and keeps /work plus a state checkpoint intact."""
import os
import subprocess
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402

INSTALLER = "build/arm64-installer/aarch64-unknown-linux-gnu/release/harness-install"
IMAGE = os.environ.get("ARM64_BUILD_IMAGE", "harnessos-build-arm64")
SEED = "22" * 32


def install(target):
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


def boot_healthy(target, env, boot_timeout):
    guest = Guest(slot="a", env=env, boot_timeout=boot_timeout)
    try:
        guest.wait_prompt(timeout=boot_timeout)
        for _ in range(90):
            health = guest.run("harnessctl health", timeout=180)
            if "overall: ok" in health:
                break
            time.sleep(3)
        else:
            raise GuestError(f"health did not become ok: {health[-600:]}")
        return guest
    except Exception:
        guest.close()
        raise


def boot_broken(target, env, boot_timeout):
    guest = Guest(slot="a", env=env, boot_timeout=boot_timeout)
    try:
        try:
            guest.wait_prompt(timeout=boot_timeout)
            raise AssertionError("broken slot unexpectedly reached a shell")
        except GuestError:
            return
    finally:
        guest.close()


def main():
    os.environ["HARNESSOS_ARCH"] = "arm64"
    target = os.path.join(REPO, "image", "out-arm64", f"harness-rollback-{os.getpid()}.img")
    nvram = os.path.join(REPO, "image", "out-arm64", "AAVMF_VARS.persist")
    for path in (target, nvram):
        try:
            os.unlink(path)
        except FileNotFoundError:
            pass
    env = {
        "HARNESSOS_DISK": target,
        "HARNESSOS_NVRAM_PERSIST": "1",
        "AAVMF_VARS": nvram,
    }
    try:
        install(target)
        guest = boot_healthy(target, env, 900)
        try:
            cmdline = guest.run("cat /proc/cmdline", timeout=30)
            print("rollback_arm64: first boot", cmdline.strip()[-200:], flush=True)
            assert "(hd0,gpt2)" in cmdline, cmdline[-800:]
            guest.run(
                "mkdir -p /work/rollback && printf 'keep-me\\n' > /work/rollback/marker && "
                "harnessctl storage checkpoint --name pre-update >/dev/null",
                timeout=60,
            )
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
            assert "applied" in applied and "/dev/vda3" in applied, applied[-1200:]
            guest.poweroff()
        finally:
            guest.close()

        for attempt in (1, 2):
            boot_broken(target, env, 120)
            time.sleep(1)

        recovered = boot_healthy(target, env, 900)
        try:
            cmdline = recovered.run("cat /proc/cmdline", timeout=30)
            assert "(hd0,gpt2)" in cmdline, cmdline[-800:]
            marker = recovered.run("cat /work/rollback/marker", timeout=30)
            assert "keep-me" in marker, marker[-400:]
            checkpoints = recovered.run("harnessctl checkpoint list", timeout=60)
            assert "pre-update" in checkpoints, checkpoints[-800:]
            print("rollback_arm64: PASS (OTA apply -> 2 failed boots -> slot A, state/work preserved)")
        finally:
            recovered.poweroff()
            recovered.close()
    finally:
        for path in (target, nvram):
            try:
                os.unlink(path)
            except OSError:
                pass


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, subprocess.CalledProcessError) as error:
        print(f"rollback_arm64: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
