#!/usr/bin/env python3
"""Phase 4: installed disk first login shows tutorial and tools work."""
import os
import subprocess
import sys
import tempfile
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402


def main():
    target = tempfile.mktemp(prefix="harness-firstboot-", suffix=".img")
    try:
        subprocess.run(["truncate", "-s", "4G", target], check=True)
        subprocess.run(
            [os.path.join(REPO, "target/release/harness-install"),
             "--target", target, "--artifacts", os.path.join(REPO, "image/out"),
             "--yes", "--force"],
            check=True, cwd=REPO, stdout=subprocess.DEVNULL,
        )
        guest = Guest(slot="a", env={"HARNESSOS_DISK": target})
        try:
            guest.wait_prompt(timeout=300)
            assert "HarnessOS — AIOS research prototype" not in guest.output, (
                "automatic tutorial is still printed at login: "
                + guest.output[-800:]
            )
            text = guest.run("harnessctl tutorial", timeout=120)
            for marker in ["HarnessOS — AIOS research prototype",
                           "harnessctl health", "harnessctl ask --stream",
                           "harnessctl tool-call calc", "llm unlock"]:
                assert marker in text, f"tutorial missing {marker!r}: {text[-800:]}"
            for _ in range(30):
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
            print("firstboot: PASS (manual tutorial, health, calc, uname/whoami/uptime, slot)")
        finally:
            guest.poweroff()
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
        print(f"firstboot: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
