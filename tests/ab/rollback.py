#!/usr/bin/env python3
"""UEFI A/B auto-rollback acceptance test.

Covers:
  1. health commit: a healthy boot sets boot_success=1 in grubenv;
  2. two early-killed boots: attempts 1 -> 2 with boot_success=0;
  3. next boot: GRUB switches to slot B (root=/dev/vda3) and commits success;
  4. power loss (SIGKILL QEMU): the GRUB attempt counter survives (writethrough);
  5. broken slot A: two failed boots switch to healthy slot B.

Run inside the build container (QEMU + OVMF + sgdisk/mtools required):
    ./tests/ab/rollback.py
"""

import os
import re
import subprocess
import sys
import time

REPO_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
RUN_QEMU = os.path.join(REPO_ROOT, "image/build/run-qemu.sh")
SMOKE = os.path.join(REPO_ROOT, "image/build/smoke.sh")
DISK_ENV = os.path.join(REPO_ROOT, "image/build/disk-env.sh")
SMOKE_LOG = os.path.join(REPO_ROOT, "image/out/smoke.log")
BUILD_SLOTS = os.path.join(REPO_ROOT, "image/build/build-slots.sh")


class TestFailure(RuntimeError):
    pass


def require(condition, message):
    if not condition:
        raise TestFailure(message)


def env(*args, timeout=180):
    result = subprocess.run(
        [DISK_ENV, *args],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    if result.returncode != 0:
        raise TestFailure(f"disk-env {' '.join(args)} failed: {result.stderr}")
    return result.stdout


def env_get(key):
    value = env("get", key).strip()
    require(value != "", f"grubenv has no {key}")
    return value


def env_set(**values):
    args = [f"{key}={value}" for key, value in values.items()]
    env("set", *args)


def reset_env(**extra):
    values = dict(boot_attempts=0, boot_success=0, default=0, llmtimeout=300)
    values.update(extra)
    env_set(**values)


def read_smoke_log():
    with open(SMOKE_LOG, errors="replace") as handle:
        return handle.read()


def boot_and_expect_healthy(readiness_timeout=900):
    """Run smoke.sh (retries) and require the full healthy markers."""
    env_vars = os.environ.copy()
    env_vars.update(SLOT="a", SMOKE_RETRIES="2")
    result = subprocess.run(
        [SMOKE],
        cwd=REPO_ROOT,
        env=env_vars,
        capture_output=True,
        text=True,
        timeout=readiness_timeout,
    )
    if result.returncode != 0:
        raise TestFailure(f"healthy boot failed: {result.stdout[-2000:]}{result.stderr[-2000:]}")
    return read_smoke_log()


def boot_and_kill(seconds=35):
    """Start QEMU, let GRUB record the attempt, then SIGKILL it (power loss)."""
    environment = os.environ.copy()
    environment["SMOKE"] = "0"
    process = subprocess.Popen(
        [RUN_QEMU],
        cwd=REPO_ROOT,
        env=environment,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    time.sleep(seconds)
    process.kill()
    try:
        process.wait(timeout=10)
    except subprocess.TimeoutExpired:
        process.kill()


def boot_smoke_direct(seconds=240):
    """Boot with smoke mode and return (exit_code, output); does not assert health."""
    environment = os.environ.copy()
    environment["SMOKE"] = "1"
    try:
        result = subprocess.run(
            [RUN_QEMU],
            cwd=REPO_ROOT,
            env=environment,
            capture_output=True,
            text=True,
            timeout=seconds,
        )
        return result.returncode, result.stdout + result.stderr
    except subprocess.TimeoutExpired as error:
        output = (error.stdout or b"").decode(errors="replace") if isinstance(error.stdout, bytes) else (error.stdout or "")
        return 124, output


def test_health_commit():
    reset_env()
    log = boot_and_expect_healthy()
    require("boot commit: boot_success=1" in log, "pid1 did not commit boot_success")
    require(env_get("boot_success") == "1", "grubenv boot_success is not 1 after healthy boot")
    require(env_get("boot_attempts") == "1", "boot_attempts should be 1 after first healthy boot")
    require(env_get("default") == "0", "default slot should be A")
    print("ab: health commit OK (boot_success=1, attempts=1)")


def test_two_failures_switch_to_b():
    reset_env()
    for expected in ("1", "2"):
        # Retry only when QEMU failed to start (attempt counter did not move).
        for _ in range(3):
            boot_and_kill()
            if env_get("boot_attempts") == expected:
                break
        require(
            env_get("boot_attempts") == expected,
            f"boot_attempts after failed boot should be {expected}, got {env_get('boot_attempts')}",
        )
        require(env_get("boot_success") == "0", "failed boot must not commit boot_success")
    require(env_get("default") == "0", "slot must not switch before the third boot")

    log = boot_and_expect_healthy()
    require(
        "root=/dev/vda3" in log,
        "GRUB did not switch to slot B after two failed boots",
    )
    require(env_get("default") == "1", "default should be slot B after rollback")
    require(env_get("boot_success") == "1", "slot B boot did not commit boot_success")
    print("ab: two failed boots -> switched to slot B and committed OK")


def test_power_loss_keeps_counter():
    reset_env()
    for _ in range(3):
        boot_and_kill(seconds=35)  # SIGKILL = power loss; writethrough persists grubenv
        if env_get("boot_attempts") == "1":
            break
    require(env_get("boot_attempts") == "1", "power loss lost the boot attempt counter")
    require(env_get("boot_success") == "0", "power loss must not count as a healthy boot")
    print("ab: power loss -> attempt counter persisted, success stayed 0")


def test_broken_slot_rollback():
    print("ab: building slots with a broken slot A")
    build_env = os.environ.copy()
    build_env.update(BROKEN_SLOT_A="1", BROKEN_SLOT_B="0", FORCE="1")
    subprocess.run([BUILD_SLOTS], cwd=REPO_ROOT, env=build_env, check=True, timeout=600)

    reset_env()
    for expected in ("1", "2"):
        output = ""
        for _ in range(3):
            code, output = boot_smoke_direct(seconds=300)
            if env_get("boot_attempts") == expected:
                break
        require(
            env_get("boot_attempts") == expected,
            f"broken boot should attempt {expected}, got {env_get('boot_attempts')}",
        )
        require(env_get("boot_success") == "0", "broken boot must not commit success")
        require("harnessd=ready" not in output, "broken slot A unexpectedly became healthy")

    output = ""
    for _ in range(3):
        code, output = boot_smoke_direct(seconds=400)
        if "HARNESSOS_SMOKE: harnessd=ready llm=ready" in output:
            break
    require("root=/dev/vda3" in output, "GRUB did not switch away from broken slot A")
    require("HARNESSOS_SMOKE: harnessd=ready llm=ready" in output, "slot B did not become healthy")
    require(env_get("default") == "1", "default should be slot B")
    require(env_get("boot_success") == "1", "slot B did not commit boot_success")
    print("ab: broken slot A -> two failed boots -> healthy slot B")

    print("ab: restoring healthy slots")
    build_env.update(BROKEN_SLOT_A="0")
    subprocess.run([BUILD_SLOTS], cwd=REPO_ROOT, env=build_env, check=True, timeout=600)
    reset_env()


def main():
    tests = [
        test_health_commit,
        test_two_failures_switch_to_b,
        test_power_loss_keeps_counter,
        test_broken_slot_rollback,
    ]
    for test in tests:
        print(f"ab: running {test.__name__}")
        test()
    print("ab: PASS")


if __name__ == "__main__":
    try:
        main()
    except TestFailure as error:
        print(f"ab: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
