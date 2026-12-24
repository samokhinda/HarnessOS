#!/usr/bin/env bash
# ISO installer test: boot ISO (UEFI, auto), install to target, boot target.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"
ISO="image/out/installer-auto.iso"
TARGET="$(mktemp -u /tmp/harness-iso-target-XXXX.img)"
VARS1="$(mktemp)"; VARS2="$(mktemp)"; LOG1="$(mktemp)"; LOG2="$(mktemp)"
cleanup() { rm -f "$TARGET" "$VARS1" "$VARS2" "$LOG1" "$LOG2"; }
trap cleanup EXIT
[ -f "$ISO" ] || AUTO=1 ISO_PATH="$ISO" ./image/build/build-installer-iso.sh
truncate -s 4G "$TARGET"
cp /usr/share/OVMF/OVMF_VARS_4M.fd "$VARS1"
set +e
timeout 1200 qemu-system-x86_64 -M pc -m 2G -smp 2 -accel tcg -cpu qemu64 \
    -boot order=d \
    -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
    -drive if=pflash,format=raw,file="$VARS1" \
    -cdrom "$ISO" \
    -drive "file=$TARGET,if=virtio,format=raw,cache=writethrough" \
    -nographic -no-reboot >"$LOG1" 2>&1
status1=$?
set -e
if ! grep -q "HARNESSOS_INSTALLER: auto target=.* status=0" "$LOG1"; then
    tail -n 100 "$LOG1" >&2
    echo "iso: installer FAIL (qemu $status1)" >&2
    exit 1
fi
echo "iso: installed target"
sgdisk -p "$TARGET" | grep -q "HarnessOS work" || {
    echo "iso: work partition missing" >&2; exit 1; }
cp /usr/share/OVMF/OVMF_VARS_4M.fd "$VARS2"
set +e
timeout 500 qemu-system-x86_64 -M pc -m 2G -smp 2 -accel tcg -cpu qemu64 \
    -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
    -drive if=pflash,format=raw,file="$VARS2" \
    -drive "file=$TARGET,if=virtio,format=raw,cache=writethrough" \
    -nographic -no-reboot >"$LOG2" 2>&1
status2=$?
set -e
if grep -q "HARNESSOS_SMOKE: harnessd=ready llm=ready" "$LOG2" \
    && grep -q "boot commit: boot_success=1" "$LOG2" \
    && [ "$status2" -eq 0 ]; then
    echo "iso: PASS (ISO install -> target smoke)"
    exit 0
fi
tail -n 80 "$LOG2" >&2
echo "iso: target boot FAIL (qemu $status2)" >&2
exit 1
