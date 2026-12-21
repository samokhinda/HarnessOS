#!/usr/bin/env bash
# A/B deploy with a health check and automatic rollback.
#
#   ./scripts/ab-deploy.sh b         # deploy slot b (rolls back to the active slot on failure)
#   ./scripts/ab-deploy.sh --rollback
#
# Health check = the QEMU smoke test for the candidate slot (pid1 mounts, cgroup2,
# model, harnessd ready, LLM self-test, clean poweroff).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

OUT="image/out"
ACTIVE_FILE="$OUT/active-slot"
PREV_FILE="$OUT/prev-slot"

MODE="${1:-}"
if [ "$MODE" = "--rollback" ]; then
    TARGET="$(cat "$PREV_FILE" 2>/dev/null || echo a)"
else
    TARGET="${SLOT:-${MODE:-b}}"
fi

if [ ! -f "$OUT/harnessos-$TARGET.img" ] || [ ! -f "$OUT/state.img" ]; then
    echo "[ab] slot images missing, building both slots..."
    ./image/build/build-slots.sh
fi

ACTIVE="$(cat "$ACTIVE_FILE" 2>/dev/null || echo a)"
echo "[ab] active slot: $ACTIVE, candidate: $TARGET"

# Legacy slot images are still used for A/B health checks until GRUB slot
# selection lands (B1 P2); force legacy boot here.
if UEFI=0 SLOT="$TARGET" SMOKE_RETRIES=1 ./image/build/smoke.sh; then
    echo "$TARGET" > "$ACTIVE_FILE"
    echo "$ACTIVE" > "$PREV_FILE"
    echo "[ab] deployed slot $TARGET (previous $ACTIVE)"
else
    echo "[ab] health check failed for slot $TARGET" >&2
    echo "$ACTIVE" > "$ACTIVE_FILE"
    echo "[ab] rolled back to slot $ACTIVE; fix the candidate and retry" >&2
    exit 1
fi
