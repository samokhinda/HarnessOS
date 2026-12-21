#!/usr/bin/env bash
# Build the static aarch64 installer binary.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

require_linux
need_cmd cargo

TARGET=aarch64-unknown-linux-gnu
export RUSTFLAGS="-C target-feature=+crt-static -A linker_messages"
export CARGO_TARGET_DIR="$BUILD_DIR/arm64-installer"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER="$CC"

cargo build --release --target "$TARGET" --manifest-path "$REPO_ROOT/installer/Cargo.toml"
BIN="$CARGO_TARGET_DIR/$TARGET/release/harness-install"
[ -x "$BIN" ] || die "missing $BIN"
file "$BIN" | grep -q "ARM aarch64" || die "installer is not aarch64"
log "installer: $BIN ($(du -h "$BIN" | cut -f1))"
