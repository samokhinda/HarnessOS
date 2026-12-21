#!/usr/bin/env bash
# Interactive ARM64 UEFI console (HVF/KVM): boot the GPT disk and keep QEMU in
# the foreground. Exit QEMU with Ctrl-A x; shut the guest down with poweroff -f.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"

[ -f "$REPO_ROOT/image/out-arm64/harnessos.img" ] \
    || die "missing image/out-arm64/harnessos.img (run make arm64-disk)"

exec "$REPO_ROOT/image/build/arm64/run-qemu-uefi.sh" "$@"
