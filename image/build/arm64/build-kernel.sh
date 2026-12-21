#!/usr/bin/env bash
# Build the HarnessOS ARM64 kernel (Image) for QEMU virt.
#
# Native on arm64, or cross on x86_64 with aarch64-linux-gnu-gcc.
# Restored from v1.9.0 and adapted to the current versions.toml / cache layout.
#
# Env: KERNEL_SRC, KERNEL_WORK_ARM64, FORCE=1, JOBS.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

require_linux
need_cmd make
need_cmd tar
need_cmd "$CC"

VERSION="$(versions_get kernel_version || echo 7.1.8)"
FRAGMENT="$REPO_ROOT/image/kernel/config.fragment.arm64"
WORK="${KERNEL_WORK_ARM64:-/tmp/harnessos-kernel-arm64}"
SRC="${KERNEL_SRC:-$WORK/linux-$VERSION}"
BUILD="$WORK/build"
OUT="$OUT_ARM/Image"

[ -f "$FRAGMENT" ] || die "missing kernel fragment: $FRAGMENT"

if [ ! -f "$SRC/Makefile" ]; then
    if [ -z "${KERNEL_SRC:-}" ]; then
        TARBALL="$CACHE_DIR/linux-$VERSION.tar.xz"
        if [ ! -f "$TARBALL" ]; then
            "$REPO_ROOT/image/build/build-kernel.sh" --config-only >/dev/null
        fi
        [ -f "$TARBALL" ] || die "kernel tarball missing: $TARBALL"
        mkdir -p "$WORK"
        log "extracting linux-$VERSION for ARM64"
        tar -xJf "$TARBALL" -C "$WORK" --no-same-owner
    fi
    SRC="${KERNEL_SRC:-$WORK/linux-$VERSION}"
    [ -f "$SRC/Makefile" ] || die "kernel source missing: $SRC"
fi

mkdir -p "$BUILD"
if [ "${FORCE:-0}" = "1" ] || [ ! -f "$BUILD/.config" ]; then
    log "configuring ARM64 kernel (defconfig + fragment)"
    make -C "$SRC" ARCH=arm64 CROSS_COMPILE="$CROSS_COMPILE" O="$BUILD" defconfig >/dev/null
    cat "$FRAGMENT" >> "$BUILD/.config"
    make -C "$SRC" ARCH=arm64 CROSS_COMPILE="$CROSS_COMPILE" O="$BUILD" olddefconfig >/dev/null
fi

log "building ARM64 Image with ${JOBS:-$(nproc)} job(s)"
make -C "$SRC" ARCH=arm64 CROSS_COMPILE="$CROSS_COMPILE" O="$BUILD" \
    -j "${JOBS:-$(nproc)}" Image >/dev/null
cp "$BUILD/arch/arm64/boot/Image" "$OUT"
log "kernel: $OUT ($(du -h "$OUT" | cut -f1))"
