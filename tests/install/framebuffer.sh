#!/usr/bin/env bash
# Phase 2 framebuffer check: OVMF + VGA, kernel must initialize simpledrm and
# the framebuffer console (display console), while serial remains available.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"
LOG="$(mktemp)"; VARS="$(mktemp)"; QEMU_LOG="$(mktemp)"
cleanup() { rm -f "$LOG" "$VARS" "$QEMU_LOG"; }
trap cleanup EXIT
cp /usr/share/OVMF/OVMF_VARS_4M.fd "$VARS"
set +e
timeout 60 qemu-system-x86_64 -M pc -m 2G -smp 2 -accel tcg -cpu qemu64 \
    -vga std -display none -serial "file:$LOG" \
    -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
    -drive if=pflash,format=raw,file="$VARS" \
    -drive "file=image/out/harnessos.img,if=virtio,format=raw,cache=writethrough" \
    -drive "file=image/out/models.img,if=virtio,format=raw" \
    -no-reboot >"$QEMU_LOG" 2>&1
status=$?
set -e
if grep -q "Initialized simpledrm" "$LOG" \
    && grep -q "Console: switching to colour frame buffer device" "$LOG" \
    && grep -q "fb0: .*frame buffer device" "$LOG"; then
    echo "framebuffer: PASS (simpledrm + framebuffer console; qemu timeout expected: $status)"
    exit 0
fi
tail -n 40 "$LOG" >&2
echo "framebuffer: FAIL" >&2
exit 1
