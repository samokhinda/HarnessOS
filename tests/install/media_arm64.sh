#!/usr/bin/env bash
# ARM64 USB-media gate: boot installer-arm64.img (ESP + ext4 payload), install
# to a second blank virtio disk, then boot the installed disk (/SMOKE).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../../image/build/lib.sh"

OUT="$REPO_ROOT/image/out-arm64"
MEDIA="${MEDIA_PATH:-$OUT/installer-arm64.img}"
WORK="$OUT/media-test"
TARGET="$WORK/target.img"
CODE="${AAVMF_CODE:-/opt/homebrew/share/qemu/edk2-aarch64-code.fd}"
VARS_SRC="${AAVMF_VARS_SRC:-/opt/homebrew/share/qemu/edk2-arm-vars.fd}"
ACCEL_MODE="${ACCEL:-auto}"
INSTALL_TIMEOUT="${INSTALL_TIMEOUT:-1800}"
BOOT_TIMEOUT="${BOOT_TIMEOUT:-600}"

need_cmd qemu-system-aarch64
[ -f "$MEDIA" ] || die "missing $MEDIA (run make arm64-installer-media)"
[ -f "$CODE" ] || die "missing AAVMF code: $CODE"
[ -f "$VARS_SRC" ] || die "missing AAVMF vars: $VARS_SRC"

rm -rf "$WORK"
mkdir -p "$WORK"
truncate -s 8G "$TARGET"
cp "$VARS_SRC" "$WORK/install-vars.fd"

if [ "$ACCEL_MODE" = "tcg" ]; then
    ACCEL_ARGS=(-accel tcg -cpu "${TCG_CPU:-cortex-a72}")
else
    ACCEL_ARGS=(-accel hvf -cpu host)
fi

log "media: boot installer USB image (timeout ${INSTALL_TIMEOUT}s)"
set +e
timeout "$INSTALL_TIMEOUT" qemu-system-aarch64 \
    -M virt -m 4G -smp 2 "${ACCEL_ARGS[@]}" \
    -drive if=pflash,format=raw,readonly=on,file="$CODE" \
    -drive if=pflash,format=raw,file="$WORK/install-vars.fd" \
    -drive "file=$MEDIA,if=virtio,format=raw" \
    -drive "file=$TARGET,if=virtio,format=raw" \
    -boot order=c -nographic -no-reboot >"$WORK/install.log" 2>&1
set -e

grep -q "HARNESSOS_INSTALLER: auto target=/dev/vdb status=0" "$WORK/install.log" \
    || { tail -n 60 "$WORK/install.log" >&2; die "media installer failed"; }
grep -q "payload mounted from /dev/vda" "$WORK/install.log" \
    || { tail -n 40 "$WORK/install.log" >&2; die "media installer did not mount the payload"; }
log "media: target written"

cp "$VARS_SRC" "$WORK/boot-vars.fd"
log "media: boot installed disk (timeout ${BOOT_TIMEOUT}s)"
set +e
timeout "$BOOT_TIMEOUT" qemu-system-aarch64 \
    -M virt -m 4G -smp 2 "${ACCEL_ARGS[@]}" \
    -drive if=pflash,format=raw,readonly=on,file="$CODE" \
    -drive if=pflash,format=raw,file="$WORK/boot-vars.fd" \
    -drive "file=$TARGET,if=virtio,format=raw" \
    -boot order=c -nographic -no-reboot >"$WORK/boot.log" 2>&1
set -e

grep -q "HARNESSOS_READY" "$WORK/boot.log" \
    || { tail -n 60 "$WORK/boot.log" >&2; die "installed system did not become ready"; }
log "ARM64 media installer PASS: USB install -> installed disk ready; logs: $WORK"
