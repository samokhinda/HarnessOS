#!/usr/bin/env bash
# VirtualBox-like boot test: same GPT image with SATA/IDE root /dev/sda*.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"
SRC="image/out/harnessos-vbox.img"
IMG="$(mktemp -u /tmp/harness-vbox-XXXX.img)"
VARS="$(mktemp)"; LOG="$(mktemp)"; TMP="$(mktemp -d)"
cleanup() { rm -f "$IMG" "$VARS" "$LOG"; rm -rf "$TMP"; }
trap cleanup EXIT
[ -f "$SRC" ] || ./image/build/build-vbox-image.sh
cp "$SRC" "$IMG"
dd if="$IMG" of="$TMP/esp.img" bs=1M skip=1 count=64 status=none
mdel -i "$TMP/esp.img" ::/SMOKE 2>/dev/null || true
printf '1\n' > "$TMP/SMOKE"
mcopy -o -i "$TMP/esp.img" "$TMP/SMOKE" ::/SMOKE
dd if="$TMP/esp.img" of="$IMG" bs=1M seek=1 conv=notrunc status=none
cp /usr/share/OVMF/OVMF_VARS_4M.fd "$VARS"
set +e
timeout 400 qemu-system-x86_64 -M pc -m 2G -smp 2 -accel tcg -cpu qemu64 \
    -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
    -drive if=pflash,format=raw,file="$VARS" \
    -drive "file=$IMG,if=ide,format=raw,cache=writethrough" \
    -nographic -no-reboot >"$LOG" 2>&1
status=$?
set -e
if grep -q "state layer: /dev/sda4" "$LOG" \
    && grep -q "model layer: mounted at /models from /dev/sda5" "$LOG" \
    && grep -q "HARNESSOS_SMOKE: harnessd=ready llm=ready" "$LOG" \
    && grep -q "boot commit: boot_success=1" "$LOG" \
    && [ "$status" -eq 0 ]; then
    echo "vbox: PASS (SATA root /dev/sda2, state sda4, model sda5, smoke)"
    exit 0
fi
tail -n 60 "$LOG" >&2
echo "vbox: FAIL (qemu $status)" >&2
exit 1
