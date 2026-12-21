#!/usr/bin/env bash
# B1 gate: basic userland tools exist and work in the installed image.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"
python3 - <<'PY'
import os, sys, time
REPO = os.path.abspath(os.getcwd())
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError

guest = Guest(slot="a", boot_timeout=300)
try:
    guest.wait_prompt(timeout=300)
    for cmd in ["git --version", "rg --version", "less --version", "nano --version"]:
        out = guest.run(cmd, timeout=60)
        assert "not found" not in out.lower(), f"{cmd}: {out[-400:]}"
        assert "no such file" not in out.lower(), f"{cmd}: {out[-400:]}"
    work = (
        "cd /work && rm -rf userland-check && mkdir userland-check && cd userland-check && "
        "git init -q && git config user.email test@example.invalid && "
        "git config user.name test && printf 'alpha\\nbeta\\n' > a.txt && "
        "git add a.txt && git commit -qm init && git status --short && rg -n beta a.txt"
    )
    out = guest.run(work, timeout=120)
    assert "beta" in out, out[-1200:]
    print("userland: PASS (git/rg/less/nano, repo workflows)")
    guest.poweroff()
finally:
    guest.close()
PY
