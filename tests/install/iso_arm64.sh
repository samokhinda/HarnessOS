#!/usr/bin/env bash
# ARM64 installer gate: boot installer-arm64.iso under AAVMF, install to a
# blank virtio disk, then boot the installed disk (/SMOKE -> ready + poweroff).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../../image/build/lib.sh"

OUT="$REPO_ROOT/image/out-arm64"
ISO="${ISO_PATH:-$OUT/installer-arm64-auto.iso}"
WORK="$OUT/install-test"
TARGET="$WORK/target.img"
CODE="${AAVMF_CODE:-/opt/homebrew/share/qemu/edk2-aarch64-code.fd}"
VARS_SRC="${AAVMF_VARS_SRC:-/opt/homebrew/share/qemu/edk2-arm-vars.fd}"
ACCEL_MODE="${ACCEL:-auto}"
INSTALL_TIMEOUT="${INSTALL_TIMEOUT:-1800}"
BOOT_TIMEOUT="${BOOT_TIMEOUT:-600}"

need_cmd qemu-system-aarch64
[ -f "$ISO" ] || die "missing $ISO (run make arm64-installer-iso)"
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

log "installer: boot ISO (timeout ${INSTALL_TIMEOUT}s)"
set +e
timeout "$INSTALL_TIMEOUT" qemu-system-aarch64 \
    -M virt -m 4G -smp 2 "${ACCEL_ARGS[@]}" \
    -drive if=pflash,format=raw,readonly=on,file="$CODE" \
    -drive if=pflash,format=raw,file="$WORK/install-vars.fd" \
    -drive "file=$ISO,media=cdrom,if=none,id=cd0" \
    -device virtio-scsi-pci -device scsi-cd,drive=cd0 \
    -drive "file=$TARGET,if=virtio,format=raw" \
    -boot order=d -nographic -no-reboot >"$WORK/install.log" 2>&1
set -e

grep -q "HARNESSOS_INSTALLER: auto target=.* status=0" "$WORK/install.log" \
    || { tail -n 60 "$WORK/install.log" >&2; die "installer failed"; }
grep -q "HARNESSOS_INSTALLER: ISO mounted" "$WORK/install.log" \
    || { tail -n 40 "$WORK/install.log" >&2; die "installer did not find the ISO payload"; }
log "installer: target written"
if command -v sgdisk >/dev/null 2>&1; then
    sgdisk -p "$TARGET" | grep -q "HarnessOS work" || die "work partition missing"
else
    docker run --rm -v "$REPO_ROOT:/work" harnessos-build         sgdisk -p "/work/image/out-arm64/install-test/target.img"         | grep -q "HarnessOS work" || die "work partition missing"
fi

cp "$VARS_SRC" "$WORK/boot-vars.fd"
log "installer: boot installed disk (timeout ${BOOT_TIMEOUT}s)"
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
log "ARM64 installer PASS: ISO install -> installed disk ready; logs: $WORK"
