#!/usr/bin/env bash
# CI gate: a broken slot must fail its health check and roll back to the active one.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

OUT="image/out"

echo "[ci] building slots with a deliberately broken slot B"
BROKEN_SLOT_B=1 FORCE=1 ./image/build/build-slots.sh >/dev/null
echo "a" > "$OUT/active-slot"

if ./scripts/ab-deploy.sh b >/tmp/ci-ab-deploy.log 2>&1; then
    echo "[ci] FAIL: broken slot B passed the health check" >&2
    cat /tmp/ci-ab-deploy.log >&2
    exit 1
fi
if [ "$(cat "$OUT/active-slot")" != "a" ]; then
    echo "[ci] FAIL: active slot is not a after rollback" >&2
    exit 1
fi
grep -q "rolled back to slot a" /tmp/ci-ab-deploy.log || {
    echo "[ci] FAIL: rollback message not found" >&2
    cat /tmp/ci-ab-deploy.log >&2
    exit 1
}
echo "[ci] rollback OK (broken slot B rejected, active slot a)"

echo "[ci] rebuilding healthy slots"
BROKEN_SLOT_B=0 FORCE=1 ./image/build/build-slots.sh >/dev/null
