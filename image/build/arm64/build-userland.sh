#!/usr/bin/env bash
# Assemble a minimal ARM64 userland for the initramfs / future rootfs.
#
# Native arm64: reuse the static busybox from the build image.
# x86_64: pull busybox-static:arm64 from Debian multiarch (old v1.9.0 path).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

require_linux
ARMROOT="$OUT_ARM/armroot"
mkdir -p "$ARMROOT/bin"

if [ "$(uname -m)" = "aarch64" ]; then
    need_cmd busybox
    cp "$(command -v busybox)" "$ARMROOT/bin/busybox"
else
    need_cmd apt-get
    need_cmd dpkg-deb
    CACHE="$BUILD_DIR/arm64-debs"
    mkdir -p "$CACHE"
    dpkg --add-architecture arm64 >/dev/null 2>&1 || true
    apt-get update -qq >/dev/null 2>&1 || true
    ( cd "$CACHE" && apt-get download busybox-static:arm64 >/dev/null 2>&1 ) \
        || die "cannot download busybox-static:arm64"
    for deb in "$CACHE"/busybox-static_*arm64.deb; do
        dpkg-deb -x "$deb" "$ARMROOT"
    done
    [ -x "$ARMROOT/bin/busybox" ] || die "busybox missing from armroot"
fi

chmod 0755 "$ARMROOT/bin/busybox"
file "$ARMROOT/bin/busybox" | grep -q "ARM aarch64" \
    || die "busybox is not an aarch64 binary"
log "arm64 userland: $ARMROOT/bin/busybox"
