#!/usr/bin/env bash
# Build the UEFI boot manager on the host (needs x86_64-unknown-uefi target).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
cargo build --release --target x86_64-unknown-uefi --manifest-path "$REPO_ROOT/crates/harness-boot/Cargo.toml"
# harness-boot is its own workspace: cargo puts artifacts under
# crates/harness-boot/target, NOT the main workspace target dir. Installing
# from the main target dir silently shipped a stale boot manager.
install -m 0644 "$REPO_ROOT/crates/harness-boot/target/x86_64-unknown-uefi/release/HarnessBoot.efi" "$OUT_DIR/HarnessBoot.efi"
log "boot manager: $OUT_DIR/HarnessBoot.efi"
