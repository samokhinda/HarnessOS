#!/usr/bin/env bash
# Build ARM64 A/B root slots, the shared state layer and the GPT disk.
#
# Env: BROKEN_SLOT_A/B=1, SLOT_MB (default 768), FORCE=1.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

require_linux
SLOT_MB="${SLOT_MB:-${IMAGE_SIZE:-768M}}"
SLOT_MB="${SLOT_MB%M}"

check_slot_capacity() {
    local rootfs="$1" need_mb
    need_mb="$(du -sm "$rootfs" | cut -f1)"
    if [ "$need_mb" -gt $((SLOT_MB * 85 / 100)) ]; then
        die "$rootfs needs ${need_mb}M, slot is ${SLOT_MB}M; raise SLOT_MB"
    fi
    log "slot capacity: $rootfs ${need_mb}M of ${SLOT_MB}M"
}

for slot in a b; do
    upper="$(echo "$slot" | tr a-z A-Z)"
    broken_var="BROKEN_SLOT_${upper}"
    broken="${!broken_var:-0}"
    log "building ARM64 slot $upper (broken=$broken)"
    ROOTFS_OUT="$OUT_ARM/rootfs-$slot" BROKEN_HARNESSD="$broken" FORCE=1 \
        "$REPO_ROOT/image/build/arm64/build-rootfs.sh"
    check_slot_capacity "$OUT_ARM/rootfs-$slot"
    ROOTFS_DIR="$OUT_ARM/rootfs-$slot" IMAGE_OUT="$OUT_ARM/harnessos-$slot.img" \
        IMAGE_SIZE="${SLOT_MB}M" IMAGE_LABEL="harnessos-$slot" FORCE=1 \
        "$REPO_ROOT/image/build/mkimage.sh"
done

# ARM64 defaults to the bundled local model, but keeps the beta DeepSeek
# profile (key provisioned) so `harnessctl llm use deepseek` works.
LLM_ACTIVE=local OUT_DIR="$OUT_ARM" FORCE=1 \
    "$REPO_ROOT/image/build/build-state.sh"

if [ "${LUKS:-0}" = "1" ]; then
    OUT_DIR="$OUT_ARM" "$REPO_ROOT/image/build/build-state-encrypted.sh"
    export STATE_LUKS=1
fi

[ -f "$OUT_ARM/active-slot" ] || echo a > "$OUT_ARM/active-slot"
log "slots: a=$(du -h "$OUT_ARM/harnessos-a.img" | cut -f1) b=$(du -h "$OUT_ARM/harnessos-b.img" | cut -f1)"

"$REPO_ROOT/image/build/arm64/build-disk.sh"
