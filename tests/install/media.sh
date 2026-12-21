#!/usr/bin/env bash
# Bootable installer media test: UEFI boot installer -> auto install to target
# -> boot installed target in UEFI and run smoke.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"
MEDIA_SRC="image/out/installer.img"
MEDIA="$(mktemp /tmp/harness-installer-media-XXXX.img)"
TARGET="$(mktemp -u /tmp/harness-media-target-XXXX.img)"
VARS1="$(mktemp)"; VARS2="$(mktemp)"; LOG1="$(mktemp)"; LOG2="$(mktemp)"
TMP="$(mktemp -d)"
cleanup() { rm -f "$MEDIA" "$TARGET" "$VARS1" "$VARS2" "$LOG1" "$LOG2"; rm -rf "$TMP"; }
trap cleanup EXIT

[ -f "$MEDIA_SRC" ] || ./image/build/build-installer-media.sh
cp "$MEDIA_SRC" "$MEDIA"
truncate -s 4G "$TARGET"

# Add /AUTO marker to a throwaway copy of the installer ESP.
dd if="$MEDIA" of="$TMP/esp.img" bs=1M skip=1 count=128 status=none
mkdir -p "$TMP"; printf '1\n' > "$TMP/AUTO"
mcopy -o -i "$TMP/esp.img" "$TMP/AUTO" ::/AUTO
dd if="$TMP/esp.img" of="$MEDIA" bs=1M seek=1 conv=notrunc status=none

cp /usr/share/OVMF/OVMF_VARS_4M.fd "$VARS1"
set +e
timeout 600 qemu-system-x86_64 -M pc -m 2G -smp 2 -accel tcg -cpu qemu64 \
    -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
    -drive if=pflash,format=raw,file="$VARS1" \
    -drive "file=$MEDIA,if=virtio,format=raw,cache=writethrough" \
    -drive "file=$TARGET,if=virtio,format=raw,cache=writethrough" \
    -nographic -no-reboot >"$LOG1" 2>&1
status1=$?
set -e
if ! grep -q "HARNESSOS_INSTALLER: auto status=0" "$LOG1"; then
    tail -n 80 "$LOG1" >&2
    echo "media: installer boot/install FAIL (qemu $status1)" >&2
    exit 1
fi
echo "media: installer installed target"

status2=1
for attempt in 1 2; do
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
        echo "media: PASS (installer -> target -> smoke, attempt $attempt)"
        exit 0
    fi
    echo "media: target boot attempt $attempt failed (qemu $status2), retrying" >&2
done
tail -n 80 "$LOG2" >&2
echo "media: installed target boot FAIL (qemu $status2)" >&2
exit 1
