#!/usr/bin/env python3
"""U2/U6 gate: install a signed user manifest and switch the default agent."""
import os
import shutil
import sys
import tempfile
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402


def main():
    model_copy = tempfile.mktemp(prefix="harness-install-models-", suffix=".img")
    source = os.path.join(REPO, "image", "out", "models.img")
    if os.path.exists(source):
        shutil.copyfile(source, model_copy)
    guest = Guest(slot="a", boot_timeout=300,
                  env={"HARNESSOS_MODEL_IMG": model_copy} if os.path.exists(model_copy) else {})
    try:
        guest.wait_prompt(timeout=300)
        for _ in range(60):
            if "a-assistant" in guest.run("harnessctl agent list", timeout=30):
                break
            time.sleep(2)
        else:
            raise GuestError("assistant missing")

        installed = guest.run(
            "harnessctl agent install /usr/share/harness/demo-user.json",
            timeout=60,
        )
        assert "agent installed: a-demo-user" in installed, installed[-1000:]
        catalog = guest.run("harnessctl agent catalog", timeout=30)
        assert "demo-user" in catalog, catalog[-1000:]
        denied = guest.run("harnessctl agent spawn demo-user", timeout=60)
        assert "Cap::Spawn" in denied or "not a subset" in denied, denied[-1000:]

        used = guest.run("harnessctl agent use a-demo-user", timeout=300)
        assert "a-demo-user" in used, used[-1000:]
        for _ in range(60):
            listing = guest.run("harnessctl agent list", timeout=30)
            if "a-demo-user" in listing and "running" in listing:
                break
            time.sleep(2)
        else:
            raise GuestError(f"demo agent not running: {listing[-1000:]}")

        answer = guest.run(
            'harnessctl run --json "Reply with the single word BLUE"', timeout=900
        )
        assert "BLUE" in answer, answer[-1200:]
        guest.run("harnessctl agent use a-assistant", timeout=300)
        print("install_use: PASS (signed install, catalog, agent use, per-agent local profile, chat)")
        guest.poweroff()
    finally:
        guest.close()
        if os.path.exists(model_copy):
            os.unlink(model_copy)


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, ValueError) as error:
        print(f"install_use: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
