#!/usr/bin/env bash
# Cross/native build of the HarnessOS Rust user space for aarch64.
#
# Static (`crt-static`), same crates as the x86_64 image. Native on arm64 or
# cross on x86_64 with the aarch64-linux-gnu toolchain.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

require_linux
need_cmd cargo

TARGET=aarch64-unknown-linux-gnu
export CARGO_TARGET_DIR="$BUILD_DIR/arm64-rust"
export CC_aarch64_unknown_linux_gnu="$CC"
export CXX_aarch64_unknown_linux_gnu="$CXX"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER="$CC"
export RUSTFLAGS="-C target-feature=+crt-static -A linker_messages"

if ! rustc --print target-list | grep -qx "$TARGET"; then
    die "rust target $TARGET is not available in this toolchain"
fi

log "building workspace for $TARGET"
cargo build --release --target "$TARGET" --workspace

SKIP_TOOLS="${SKIP_TOOLS:-0}"
FORCE_TOOLS="${FORCE_TOOLS:-0}"
for crate in tools/example-fs-read tools/fs-write tools/fs-edit tools/calc \
             tools/http-fetch tools/http-download tools/git-fetch tools/net-ping tools/mcp-echo; do
    binary="$(basename "$crate")"
    case "$crate" in
        tools/example-fs-read) binary="fs-read" ;;
    esac
    built="$CARGO_TARGET_DIR/$TARGET/release/$binary"
    newer=""
    if [ -x "$built" ]; then
        search_paths=("$crate/src")
        # Only tools that actually depend on the shared net-client need to be
        # rebuilt when its source changes; including it for every tool caused
        # spurious rebuilds (and network downloads) of unrelated crates.
        if grep -q 'path *= *"\.\./net-client"' "$crate/Cargo.toml" 2>/dev/null; then
            search_paths+=("$REPO_ROOT/tools/net-client/src")
        fi
        newer="$(find "${search_paths[@]}" -type f -name '*.rs' \
            -newer "$built" -print -quit 2>/dev/null || true)"
    fi
    if [ "$FORCE_TOOLS" != "1" ] && [ -x "$built" ] && \
        { [ "$SKIP_TOOLS" = "1" ] || [ -z "$newer" ]; }; then
        log "skipping unchanged $crate ($binary)"
        continue
    fi
    log "building $crate for $TARGET"
    cargo build --release --target "$TARGET" --manifest-path "$crate/Cargo.toml"
done

log "ARM64 Rust binaries: $CARGO_TARGET_DIR/$TARGET/release"
