#!/usr/bin/env bash
# M5 gate: dev trust roots must not pass the production-trust check.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"

if ./scripts/check-production-trust.sh image/agents >/dev/null 2>&1; then
    echo "trust_separation: FAIL: dev keys accepted as production trust" >&2
    exit 1
fi
echo "trust_separation: dev keys rejected"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
python3 - "$TMP" <<'PY'
import pathlib, secrets, sys
root = pathlib.Path(sys.argv[1])
for kind in ("agent", "tool", "runtime"):
    (root / f"{kind}.pub").write_text(secrets.token_hex(32) + "\n")
PY
./scripts/check-production-trust.sh "$TMP" >/dev/null
echo "trust_separation: distinct production keys accepted"

printf 'secret\n' > "$TMP/tool.seed"
if ./scripts/check-production-trust.sh "$TMP" >/dev/null 2>&1; then
    echo "trust_separation: FAIL: seed material accepted" >&2
    exit 1
fi
rm -f "$TMP/tool.seed"
echo "trust_separation: seed material rejected"

if [ "$(uname -s)" = "Linux" ]; then
    if HARNESSOS_PRODUCTION=1 HARNESSOS_TRUST_DIR="$REPO_ROOT/image/agents" \
        ./image/build/make-release.sh >/dev/null 2>&1; then
        echo "trust_separation: FAIL: production release accepted dev trust" >&2
        exit 1
    fi
    echo "trust_separation: production release rejects dev trust"
fi
echo "trust_separation: PASS"
