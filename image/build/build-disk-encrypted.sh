#!/usr/bin/env bash
# Build a UEFI-bootable GPT disk image: ESP + slot A + slot B + shared state.
#
# Layout (MiB):
#   1    .. 65   ESP (FAT32): GRUB EFI, grub.cfg, grubenv, bzImage
#   65   .. 321  slot A (ext4, root=/dev/vda2)
#   321  .. 577  slot B (ext4, root=/dev/vda3)
#   577  .. 705  state  (ext4, /dev/vda4 -> /var/lib/harness)
#
# Requires: sgdisk, mkfs.vfat, mtools, grub-mkstandalone, grub-editenv,
# mkfs.ext4, dd. No loop mounts are used (Docker-friendly).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

require_linux
for tool in sgdisk mkfs.vfat mcopy mmd mdel grub-mkstandalone grub-editenv dd; do
    need_cmd "$tool"
done

OUT="$OUT_DIR"
DISK="$OUT/harnessos-encrypted.img"
ESP_MB=64
SLOT_MB=256
STATE_MB=128
TOTAL_MB=$((1 + ESP_MB + SLOT_MB + SLOT_MB + STATE_MB + 1))

[ -f "$OUT/bzImage" ] || die "missing $OUT/bzImage (run build-kernel.sh)"
[ -d "$OUT/rootfs-a" ] || die "missing $OUT/rootfs-a (run build-slots.sh)"
[ -d "$OUT/rootfs-b" ] || die "missing $OUT/rootfs-b (run build-slots.sh)"
[ -d "$OUT/state-stage" ] || "$REPO_ROOT/image/build/build-state.sh"

STAGE="$OUT/disk-stage"
rm -rf "$STAGE"
mkdir -p "$STAGE"

log "building GRUB EFI"
grub-mkstandalone -O x86_64-efi -o "$STAGE/BOOTX64.EFI" \
    --modules="part_gpt part_msdos fat ext2 normal linux boot configfile search loadenv serial terminal test eval echo true" \
    --locales="" --fonts="" --themes="" \
    "boot/grub/grub.cfg=$REPO_ROOT/image/grub/grub.cfg"
grub-editenv "$STAGE/grubenv" create

log "creating ESP (${ESP_MB}M)"
truncate -s "${ESP_MB}M" "$STAGE/esp.img"
mkfs.vfat -F 32 -n HARNESSOS "$STAGE/esp.img"
mmd -i "$STAGE/esp.img" ::/EFI ::/EFI/BOOT
mcopy -i "$STAGE/esp.img" "$STAGE/BOOTX64.EFI" ::/EFI/BOOT/BOOTX64.EFI
mcopy -i "$STAGE/esp.img" "$REPO_ROOT/image/grub/grub.cfg" ::/EFI/BOOT/grub.cfg
mcopy -i "$STAGE/esp.img" "$STAGE/grubenv" ::/EFI/BOOT/grubenv
mcopy -i "$STAGE/esp.img" "$OUT/bzImage" ::/bzImage

log "creating slot images (${SLOT_MB}M each, state ${STATE_MB}M)"
truncate -s "${SLOT_MB}M" "$STAGE/slot-a.img"
mkfs.ext4 -q -F -L harnessos-a -d "$OUT/rootfs-a" "$STAGE/slot-a.img"
truncate -s "${SLOT_MB}M" "$STAGE/slot-b.img"
mkfs.ext4 -q -F -L harnessos-b -d "$OUT/rootfs-b" "$STAGE/slot-b.img"
[ -f "$OUT/state.luks" ] || die "missing $OUT/state.luks (run build-state-encrypted.sh)"
cp "$OUT/state.luks" "$STAGE/state.img"

log "assembling GPT disk (${TOTAL_MB}M)"
rm -f "$DISK"
truncate -s "${TOTAL_MB}M" "$DISK"
sgdisk -Z "$DISK" >/dev/null
# 2048-sector (1 MiB) alignment; sizes in 512-byte sectors.
sgdisk -a 2048 \
    -n 1:2048:133119 -t 1:ef00 -c 1:"ESP" \
    -n 2:133120:657407 -t 2:8300 -c 2:"HarnessOS A" \
    -n 3:657408:1181695 -t 3:8300 -c 3:"HarnessOS B" \
    -n 4:1181696:1443839 -t 4:8300 -c 4:"HarnessOS state" \
    "$DISK" >/dev/null

dd if="$STAGE/esp.img" of="$DISK" bs=1M seek=1 conv=notrunc status=none
dd if="$STAGE/slot-a.img" of="$DISK" bs=1M seek=65 conv=notrunc status=none
dd if="$STAGE/slot-b.img" of="$DISK" bs=1M seek=321 conv=notrunc status=none
dd if="$STAGE/state.img" of="$DISK" bs=1M seek=577 conv=notrunc status=none

sgdisk -v "$DISK" | tail -2
log "disk: $DISK (${TOTAL_MB}M, GPT: ESP + slot A + slot B + state)"
