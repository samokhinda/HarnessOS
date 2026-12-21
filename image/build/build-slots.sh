#!/usr/bin/env bash
# Build two A/B root slots and the shared state layer.
#
# Env:
#   BROKEN_SLOT_B=1  build slot B with a deliberately failing harnessd
#                    (used by tests/ab rollback verification)
#   FORCE=1          rebuild everything
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

require_linux
BROKEN_A="${BROKEN_SLOT_A:-0}"
BROKEN_B="${BROKEN_SLOT_B:-0}"

# Fail fast when the staged rootfs cannot fit the slot: a full root filesystem
# makes every log write fail with ENOSPC.
check_slot_capacity() {
    local rootfs="$1" size="${IMAGE_SIZE:-768M}" need_mb slot_mb
    slot_mb="${size%M}"
    case "$slot_mb" in
        ''|*[!0-9]*) die "IMAGE_SIZE must be in MiB (e.g. 768M): $size" ;;
    esac
    need_mb="$(du -sm "$rootfs" | cut -f1)"
    if [ "$need_mb" -gt $((slot_mb * 85 / 100)) ]; then
        die "$rootfs needs ${need_mb}M, slot is ${slot_mb}M; raise IMAGE_SIZE/SLOT_MB"
    fi
    log "slot capacity: $rootfs ${need_mb}M of ${slot_mb}M"
}

log "building slot A (broken=$BROKEN_A)"
ROOTFS_OUT="$OUT_DIR/rootfs-a" BROKEN_HARNESSD="$BROKEN_A" FORCE=1 \
    "$REPO_ROOT/image/build/build-rootfs.sh"
check_slot_capacity "$OUT_DIR/rootfs-a"
ROOTFS_DIR="$OUT_DIR/rootfs-a" IMAGE_OUT="$OUT_DIR/harnessos-a.img" IMAGE_SIZE="${IMAGE_SIZE:-768M}" \
    IMAGE_LABEL="harnessos-a" FORCE=1 "$REPO_ROOT/image/build/mkimage.sh"

log "building slot B (broken=$BROKEN_B)"
ROOTFS_OUT="$OUT_DIR/rootfs-b" BROKEN_HARNESSD="$BROKEN_B" FORCE=1 \
    "$REPO_ROOT/image/build/build-rootfs.sh"
check_slot_capacity "$OUT_DIR/rootfs-b"
ROOTFS_DIR="$OUT_DIR/rootfs-b" IMAGE_OUT="$OUT_DIR/harnessos-b.img" IMAGE_SIZE="${IMAGE_SIZE:-768M}" \
    IMAGE_LABEL="harnessos-b" FORCE=1 "$REPO_ROOT/image/build/mkimage.sh"

"$REPO_ROOT/image/build/build-state.sh"

if [ ! -f "$OUT_DIR/active-slot" ]; then
    echo "a" > "$OUT_DIR/active-slot"
fi
log "slots: a=$(du -h "$OUT_DIR/harnessos-a.img" | cut -f1) b=$(du -h "$OUT_DIR/harnessos-b.img" | cut -f1), active=$(cat "$OUT_DIR/active-slot")"

# Build the UEFI GPT disk (ESP + both slots + state) when the tooling is present.
if [ "${BUILD_DISK:-1}" = "1" ] && command -v grub-mkstandalone >/dev/null 2>&1 \
    && command -v sgdisk >/dev/null 2>&1; then
    "$REPO_ROOT/image/build/build-disk.sh"
else
    log "UEFI disk skipped (set BUILD_DISK=1 and install grub/ovmf tooling)"
fi
