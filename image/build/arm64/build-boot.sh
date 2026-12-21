#!/usr/bin/env bash
# Build the ARM64 HarnessBoot UEFI manager (aarch64-unknown-uefi).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

require_linux
need_cmd cargo

TARGET=aarch64-unknown-uefi
cargo build --release --target "$TARGET" \
    --manifest-path "$REPO_ROOT/crates/harness-boot/Cargo.toml"
# harness-boot is its own workspace: artifacts land under crates/harness-boot/target.
BIN="$REPO_ROOT/crates/harness-boot/target/$TARGET/release/HarnessBoot.efi"
[ -f "$BIN" ] || die "missing $BIN"
install -m 0644 "$BIN" "$OUT_ARM/HarnessBoot.efi"
file "$OUT_ARM/HarnessBoot.efi"
log "boot manager: $OUT_ARM/HarnessBoot.efi"
