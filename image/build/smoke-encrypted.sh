#!/usr/bin/env bash
# Smoke test for the LUKS2 encrypted state layer (x86 UEFI).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
require_linux
OUT="$OUT_DIR"
KEY="$OUT/state.luks.key"
DISK="$OUT/harnessos-encrypted.img"
LOG="$OUT/luks-smoke.log"
[ -f "$KEY" ] || die "missing $KEY (run encrypted-state)"
[ -f "$DISK" ] || die "missing $DISK (run encrypted-disk)"
set +e
STATE_KEY_FILE="$KEY" HARNESSOS_DISK="$DISK" SMOKE=1 timeout "${SMOKE_TIMEOUT:-600}" \
    "$REPO_ROOT/image/build/run-qemu.sh" >"$LOG" 2>&1
status=$?
set -e
if grep -q "state layer: /dev/vda4 unlocked (LUKS)" "$LOG" \
    && grep -q "state layer: /dev/mapper/harness-state mounted" "$LOG" \
    && grep -q "HARNESSOS_SMOKE: harnessd=ready llm=ready" "$LOG" \
    && [ "$status" -eq 0 ]; then
    log "LUKS PASS: encrypted state unlocked and mounted, harnessd/LLM ok"
    exit 0
fi
tail -n 50 "$LOG" >&2
die "LUKS smoke FAIL (qemu $status); log: $LOG"
