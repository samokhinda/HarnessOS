#!/usr/bin/env bash
# ARM64 installer TUI smoke: boot the interactive ISO (AUTO=0) and verify the
# dialog-based installer starts (no automatic install).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../../image/build/lib.sh"

OUT="$REPO_ROOT/image/out-arm64"
ISO="${TUI_ISO:-$OUT/installer-arm64.iso}"
WORK="$OUT/tui-test"
CODE="${AAVMF_CODE:-/opt/homebrew/share/qemu/edk2-aarch64-code.fd}"
VARS_SRC="${AAVMF_VARS_SRC:-/opt/homebrew/share/qemu/edk2-arm-vars.fd}"

need_cmd qemu-system-aarch64
[ -f "$VARS_SRC" ] || die "missing AAVMF vars: $VARS_SRC"
if [ ! -f "$ISO" ]; then
    log "tui: building interactive ISO"
    docker run --rm --platform linux/arm64 -v "$REPO_ROOT:/work" -w /work \
        harnessos-build-arm64 env AUTO=0 ISO_PATH="/work/image/out-arm64/installer-arm64.iso" \
        ./image/build/arm64/build-installer-iso.sh >/dev/null
fi

rm -rf "$WORK"; mkdir -p "$WORK"
truncate -s 4G "$WORK/target.img"
cp "$VARS_SRC" "$WORK/vars.fd"
set +e
timeout 60 qemu-system-aarch64 \
    -M virt -m 2G -smp 2 -accel hvf -cpu host \
    -drive if=pflash,format=raw,readonly=on,file="$CODE" \
    -drive if=pflash,format=raw,file="$WORK/vars.fd" \
    -drive "file=$ISO,media=cdrom,if=none,id=cd0" \
    -device virtio-scsi-pci -device scsi-cd,drive=cd0 \
    -drive "file=$WORK/target.img,if=virtio,format=raw" \
    -boot order=d -nographic -no-reboot >"$WORK/tui.log" 2>&1
set -e
grep -aq "Выберите целевой диск" "$WORK/tui.log" \
    || { tail -n 40 "$WORK/tui.log" >&2; die "installer TUI did not start"; }
log "ARM64 installer TUI PASS: dialog started; log: $WORK/tui.log"
