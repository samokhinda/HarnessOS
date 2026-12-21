#!/usr/bin/env bash
# Build the ext4 image from the staged rootfs.
#
# Env: IMAGE_SIZE (default 256M), FORCE=1 to rebuild.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

require_linux
need_cmd mkfs.ext4

ROOTFS="${ROOTFS_DIR:-$OUT_DIR/rootfs}"
IMG="${IMAGE_OUT:-$OUT_DIR/harnessos.img}"
SIZE="${IMAGE_SIZE:-256M}"
LABEL="${IMAGE_LABEL:-harnessos}"

[ -d "$ROOTFS" ] || die "rootfs missing: run build-rootfs.sh first"

if [ -f "$IMG" ] && [ "${FORCE:-0}" != "1" ]; then
    log "image exists: $IMG (set FORCE=1 to rebuild)"
    exit 0
fi

rm -f "$IMG"
truncate -s "$SIZE" "$IMG"
log "creating ext4 image ($SIZE) from rootfs"
mkfs.ext4 -q -F -L "$LABEL" -d "$ROOTFS" "$IMG"
log "image: $IMG ($(du -h "$IMG" | cut -f1))"
