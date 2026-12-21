#!/usr/bin/env bash
# Build the HarnessOS kernel: LFS-pinned Linux source + image/kernel/config.fragment.
#
# Env:
#   KERNEL_VERSION  version to download (default 7.1.8, as pinned by LFS 13.1)
#   KERNEL_SRC      use an existing source tree instead of downloading
#   JOBS            parallel build jobs (default: nproc)
#   FORCE=1         rebuild even if the image already exists
#
# Usage: build-kernel.sh [--config-only]
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

PINNED_VERSION="$(versions_get kernel_version || true)"
KERNEL_VERSION="${KERNEL_VERSION:-${PINNED_VERSION:-7.1.8}}"
if [ -n "$PINNED_VERSION" ] && [ "$KERNEL_VERSION" = "$PINNED_VERSION" ]; then
    KERNEL_URL="${KERNEL_URL:-$(versions_get kernel_url)}"
    KERNEL_SHA256="${KERNEL_SHA256:-$(versions_get kernel_sha256)}"
else
    KERNEL_URL="${KERNEL_URL:-https://cdn.kernel.org/pub/linux/kernel/v7.x/linux-$KERNEL_VERSION.tar.xz}"
    KERNEL_SHA256="${KERNEL_SHA256:-}"
fi
KERNEL_SRC="${KERNEL_SRC:-}"
FRAGMENT="$REPO_ROOT/image/kernel/config.fragment"
# Kernel sources and objects live outside the workspace: Docker Desktop virtiofs
# is slow and tar can fail on its directory renames. Only the bzImage is copied
# back into the workspace.
KERNEL_WORK="${KERNEL_WORK:-/tmp/harnessos-kernel}"
KBUILD="$KERNEL_WORK/build"
JOBS="${JOBS:-$(nproc)}"
OUT="$OUT_DIR/bzImage"

CONFIG_ONLY=0
for arg in "$@"; do
    case "$arg" in
        --config-only) CONFIG_ONLY=1 ;;
        *) die "build-kernel: unknown argument: $arg" ;;
    esac
done

require_linux
need_cmd make
need_cmd tar
[ -f "$FRAGMENT" ] || die "missing kernel config fragment: $FRAGMENT"

if [ -n "$KERNEL_SRC" ]; then
    [ -d "$KERNEL_SRC" ] || die "KERNEL_SRC is not a directory: $KERNEL_SRC"
    SRC="$KERNEL_SRC"
    TARBALL=""
else
    SRC="$KERNEL_WORK/linux-$KERNEL_VERSION"
    TARBALL="$CACHE_DIR/linux-$KERNEL_VERSION.tar.xz"
fi

# Verify a cached tarball even when the kernel image already exists, so a pinned
# build never silently uses a corrupted cache.
if [ -n "$TARBALL" ] && [ -f "$TARBALL" ] && [ -n "$KERNEL_SHA256" ]; then
    actual="$(sha256sum "$TARBALL" | awk '{print $1}')"
    if [ "$actual" != "$KERNEL_SHA256" ]; then
        rm -f "$TARBALL"
        die "kernel tarball sha256 mismatch (expected $KERNEL_SHA256, got $actual); cache removed"
    fi
    log "kernel tarball sha256 OK"
fi

if [ "$CONFIG_ONLY" != "1" ]; then
    skip_if_present "$OUT" "kernel image"
fi

if [ -n "$TARBALL" ] && [ ! -f "$SRC/Makefile" ]; then
    if [ ! -f "$TARBALL" ]; then
        need_cmd curl
        log "downloading linux-$KERNEL_VERSION"
        curl -fL --retry 3 "$KERNEL_URL" -o "$TARBALL"
        verify_sha256 "$TARBALL" "$KERNEL_SHA256" "kernel tarball"
    fi
    log "extracting $(basename "$TARBALL") into $KERNEL_WORK"
    rm -rf "$SRC"
    mkdir -p "$KERNEL_WORK"
    tar -xJf "$TARBALL" -C "$KERNEL_WORK" --no-same-owner
fi
if [ -n "$TARBALL" ]; then
    [ -f "$SRC/Makefile" ] || die "kernel source looks broken: $SRC"
fi

mkdir -p "$KBUILD"
log "configuring kernel (defconfig + config.fragment)"
make -C "$SRC" O="$KBUILD" defconfig >/dev/null
cat "$FRAGMENT" >> "$KBUILD/.config"
make -C "$SRC" O="$KBUILD" olddefconfig >/dev/null

log "configuration: $(grep -c '^CONFIG_.*=y' "$KBUILD/.config") built-in options"

if [ "$CONFIG_ONLY" = "1" ]; then
    log "config only: $KBUILD/.config"
    exit 0
fi

log "building kernel with $JOBS job(s)"
make -C "$SRC" O="$KBUILD" -j"$JOBS" bzImage >/dev/null 2>&1 \
    || die "kernel build failed (run 'make -C $SRC O=$KBUILD bzImage' for details)"

cp "$KBUILD/arch/x86/boot/bzImage" "$OUT"
log "kernel: $OUT ($(du -h "$OUT" | cut -f1))"
