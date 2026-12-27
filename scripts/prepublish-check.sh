#!/usr/bin/env bash
# Quick checks before pushing/publishing HarnessOS.
#
# It is not a guarantee, but catches the usual accidents: secrets in tracked
# files, personal paths, a beta provider key baked into built images, and a
# dirty tree. Run from the repository root: `bash scripts/prepublish-check.sh`.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
fail=0

say() { printf '\033[1;34m[prepublish]\033[0m %s\n' "$*"; }
bad() { printf '\033[1;31m[prepublish] FAIL:\033[0m %s\n' "$*"; fail=1; }

say "tracked files: $(git ls-files | wc -l | tr -d ' ')"

# 1. Working tree.
if ! git diff --quiet || ! git diff --cached --quiet; then
    bad "uncommitted changes in the working tree"
fi

# 2. Tracked secrets.
if git grep -I -n -E 'sk-[A-Za-z0-9]{16,}|BEGIN [A-Z ]*PRIVATE KEY|ssh-(ed25519|rsa) [A-Za-z0-9+/]{40,}' -- . >/tmp/harnessos-secrets.txt 2>/dev/null; then
    # Known safe placeholders in tests/fixtures are allowed.
    if grep -vE 'sk-(should-not-leak|ui-check)' /tmp/harnessos-secrets.txt | grep -q .; then
        bad "possible secret in tracked files (see above)"
        grep -vE 'sk-(should-not-leak|ui-check)' /tmp/harnessos-secrets.txt | head -10
    fi
fi
rm -f /tmp/harnessos-secrets.txt

# 3. Key files must never be tracked.
if git ls-files | grep -qiE '(^|/)(.*\.(key|pem|p12|pfx)|id_rsa|id_ed25519)$'; then
    bad "key-like file is tracked:"
    git ls-files | grep -iE '(^|/)(.*\.(key|pem|p12|pfx)|id_rsa|id_ed25519)$'
fi

# 3b. Signing seeds must never be tracked (dev or release).
if git ls-files | grep -qiE '(\.seed$|-dev\.seed$|agent-local\.key$)'; then
    bad "signing seed is tracked:"
    git ls-files | grep -iE '(\.seed$|-dev\.seed$|agent-local\.key$)'
fi

# 4. Personal paths / identities.
if git grep -I -n -E '/Users/[A-Za-z0-9_.-]+/|/home/[A-Za-z0-9_.-]+/|samokhinda@|sever29' -- . ':!scripts/prepublish-check.sh' >/tmp/harnessos-paths.txt 2>/dev/null; then
    # /home/harness-agent is the fixed service account inside the OS image.
    grep -v '/home/harness-agent/' /tmp/harnessos-paths.txt >/tmp/harnessos-paths-real.txt || true
    if [ -s /tmp/harnessos-paths-real.txt ]; then
        bad "personal paths or identity in tracked files"
        head -10 /tmp/harnessos-paths-real.txt
    fi
fi
rm -f /tmp/harnessos-paths-real.txt
rm -f /tmp/harnessos-paths.txt

# 5. A local beta key means built images in image/out + dist/ contain it.
if [ -f image/llm/beta-deepseek.key ]; then
    bad "image/llm/beta-deepseek.key exists locally — do NOT publish image/out/* or dist/* built with it; rebuild without the key (or rotate it first)"
fi
if [ -f image/out/state-stage/llm/deepseek.key ]; then
    bad "image/out/state-stage/llm/deepseek.key exists — current images/ISOs contain a provider key; rebuild state without it before publishing artifacts"
fi

# 6. Third-party reference dumps (keep the repo self-contained and clean).
if git ls-files | grep -q 'docs/archive/llms-full.md'; then
    bad "third-party docs dump docs/archive/llms-full.md is tracked"
fi

# 7. Config / manifest validation (fast).
if command -v python3 >/dev/null 2>&1; then
    python3 scripts/validate-config.py --self-test >/dev/null || bad "validate-config --self-test failed"
    python3 scripts/validate-config.py >/dev/null || bad "validate-config failed"
fi

if [ "$fail" -eq 0 ]; then
    say "OK — ready to push (still verify CI and the diff)"
else
    say "Fix the items above before publishing"
    exit 1
fi
