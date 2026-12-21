#!/usr/bin/env bash
# Build a bootable ARM64 USB installer image: ESP (GRUB+kernel+initramfs) and
# an ext4 payload partition (models, rootfs slots, state, target grub.cfg).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

require_linux
for tool in sgdisk mkfs.vfat mkfs.ext4 mcopy mmd grub-mkstandalone truncate dd; do
    need_cmd "$tool"
done

OUT="$OUT_ARM"
MEDIA="${MEDIA_PATH:-$OUT/installer-arm64.img}"
STAGE="$OUT/media-stage"
ESP_MB=256
ISO_STAGE="$OUT/iso-stage/iso"

[ -d "$ISO_STAGE/payload" ] || die "missing ISO payload (run build-installer-iso.sh first)"
[ -f "$ISO_STAGE/boot/Image" ] || die "missing installer Image"
[ -f "$ISO_STAGE/boot/initrd.img" ] || die "missing installer initramfs"

rm -rf "$STAGE"
mkdir -p "$STAGE/esp"

cat > "$STAGE/grub.cfg" <<'GRUB'
set default=0
set timeout=1
menuentry "Install HarnessOS (ARM64 USB)" {
    linux (hd0,gpt1)/boot/Image console=ttyAMA0 rdinit=/init harnessos.installer.auto=1 harnessos.installer.target=/dev/vdb
    initrd (hd0,gpt1)/boot/initrd.img
}
GRUB

log "building media GRUB EFI"
grub-mkstandalone -O arm64-efi -o "$STAGE/BOOTAA64.EFI" \
    --modules="part_gpt fat ext2 normal linux fdt configfile search serial terminal test eval echo true" \
    --locales="" --fonts="" --themes="" \
    "boot/grub/grub.cfg=$STAGE/grub.cfg"

truncate -s "${ESP_MB}M" "$STAGE/esp.img"
mkfs.vfat -F 32 -n HARNESSOSI "$STAGE/esp.img"
mmd -i "$STAGE/esp.img" ::/EFI ::/EFI/BOOT ::/boot
mcopy -i "$STAGE/esp.img" "$STAGE/BOOTAA64.EFI" ::/EFI/BOOT/BOOTAA64.EFI
mcopy -i "$STAGE/esp.img" "$STAGE/grub.cfg" ::/EFI/BOOT/grub.cfg
mcopy -i "$STAGE/esp.img" "$ISO_STAGE/boot/Image" ::/boot/Image
mcopy -i "$STAGE/esp.img" "$ISO_STAGE/boot/initrd.img" ::/boot/initrd.img

PAYLOAD_MB=$(( $(du -sm "$ISO_STAGE/payload" | cut -f1) + 64 ))
ROOT_MB=1024
TOTAL_MB=$((1 + ESP_MB + ROOT_MB + PAYLOAD_MB + 1))
log "media: payload ${PAYLOAD_MB}M, total ${TOTAL_MB}M"

# The payload partition is a plain ext4 filesystem; the installer initramfs
# mounts it read-only (same layout as the ISO payload directory).
truncate -s "${PAYLOAD_MB}M" "$STAGE/payload.img"
mkfs.ext4 -q -F -L harnessos-payload -d "$ISO_STAGE/payload" "$STAGE/payload.img"

rm -f "$MEDIA"
truncate -s "${TOTAL_MB}M" "$MEDIA"
sgdisk -Z "$MEDIA" >/dev/null
sgdisk -a 2048 \
    -n 1:2048:$((2048 + ESP_MB * 2048 - 1)) -t 1:ef00 -c 1:"ESP" \
    -n 2:$((2048 + ESP_MB * 2048)):$((2048 + (ESP_MB + PAYLOAD_MB) * 2048 - 1)) -t 2:8300 -c 2:"Payload" \
    "$MEDIA" >/dev/null
dd if="$STAGE/esp.img" of="$MEDIA" bs=1M seek=1 conv=notrunc status=none
dd if="$STAGE/payload.img" of="$MEDIA" bs=1M seek=$((1 + ESP_MB)) conv=notrunc status=none
log "installer media: $MEDIA ($(du -h "$MEDIA" | cut -f1))"
