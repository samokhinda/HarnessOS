#!/usr/bin/env bash
# Read/write the GRUB environment block inside the ESP of the GPT disk.
#
#   ./image/build/disk-env.sh dump
#   ./image/build/disk-env.sh get default
#   ./image/build/disk-env.sh set boot_attempts=2
#   ./image/build/disk-env.sh set default=1 boot_success=0
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

require_linux
for tool in dd mcopy grub-editenv; do
    need_cmd "$tool"
done

DISK="$OUT_DIR/harnessos.img"
[ -f "$DISK" ] || die "missing $DISK (run build-disk.sh)"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
dd if="$DISK" of="$TMP/esp.img" bs=1M skip=1 count=64 status=none
if ! mcopy -i "$TMP/esp.img" ::/EFI/BOOT/grubenv "$TMP/grubenv" 2>/dev/null; then
    grub-editenv "$TMP/grubenv" create
fi

command="${1:-dump}"
shift || true
case "$command" in
    dump) grub-editenv "$TMP/grubenv" list ;;
    get) grub-editenv "$TMP/grubenv" list | sed -n "s/^${1}=//p" ;;
    set)
        [ "$#" -ge 1 ] || die "usage: disk-env.sh set KEY=VALUE [...]"
        grub-editenv "$TMP/grubenv" set "$@"
        grub-editenv "$TMP/grubenv" list
        ;;
    unset)
        grub-editenv "$TMP/grubenv" unset "$@"
        ;;
    *) die "unknown command '$command' (dump|get|set|unset)" ;;
esac

if [ "$command" = "set" ] || [ "$command" = "unset" ]; then
    mcopy -o -i "$TMP/esp.img" "$TMP/grubenv" ::/EFI/BOOT/grubenv
    dd if="$TMP/esp.img" of="$DISK" bs=1M seek=1 conv=notrunc status=none
fi
