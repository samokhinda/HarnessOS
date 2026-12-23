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
DISK="$OUT/harnessos.img"
ESP_MB=64
# Keep slots large enough for the rootfs and runtime logs; 512M slots ran out
# of space and made every log write fail with ENOSPC.
SLOT_MB="${SLOT_MB:-${IMAGE_SIZE:-768M}}"
SLOT_MB="${SLOT_MB%M}"
STATE_MB=128
BOOT_MB=8
WORK_MB="${WORK_MB:-512}"
TOTAL_MB=$((1 + ESP_MB + SLOT_MB + SLOT_MB + STATE_MB + BOOT_MB + WORK_MB + 1))

[ -f "$OUT/bzImage" ] || die "missing $OUT/bzImage (run build-kernel.sh)"
[ -d "$OUT/rootfs-a" ] || die "missing $OUT/rootfs-a (run build-slots.sh)"
[ -d "$OUT/rootfs-b" ] || die "missing $OUT/rootfs-b (run build-slots.sh)"
[ -d "$OUT/state-stage" ] || "$REPO_ROOT/image/build/build-state.sh"

STAGE="$OUT/disk-stage"
rm -rf "$STAGE"
mkdir -p "$STAGE"

log "building GRUB EFI A/B"
for slot in a b; do
    cfg="$STAGE/grub-$slot.cfg"
    sed -e 's|^load_env.*|set default='"$( [ "$slot" = a ] && echo 0 || echo 1 )"'|'         -e 's|^save_env.*||' "$REPO_ROOT/image/grub/grub.cfg" > "$cfg"
    grub-mkstandalone -O x86_64-efi -o "$STAGE/grub-$slot.efi" \
        --modules="part_gpt part_msdos fat ext2 normal linux boot configfile search loadenv serial terminal test eval echo true" \
        --locales="" --fonts="" --themes="" \
        "boot/grub/grub.cfg=$cfg"
done
[ -f "$OUT/HarnessBoot.efi" ] || die "missing $OUT/HarnessBoot.efi (run image/build/build-boot.sh on a host with x86_64-unknown-uefi)"
cp "$OUT/HarnessBoot.efi" "$STAGE/BOOTX64.EFI"
grub-editenv "$STAGE/grubenv" create

log "creating ESP (${ESP_MB}M)"
truncate -s "${ESP_MB}M" "$STAGE/esp.img"
mkfs.vfat -F 32 -n HARNESSOS "$STAGE/esp.img"
mmd -i "$STAGE/esp.img" ::/EFI ::/EFI/BOOT
mcopy -i "$STAGE/esp.img" "$STAGE/BOOTX64.EFI" ::/EFI/BOOT/BOOTX64.EFI
mcopy -i "$STAGE/esp.img" "$STAGE/grub-a.efi" ::/EFI/BOOT/grub-a.efi
mcopy -i "$STAGE/esp.img" "$STAGE/grub-b.efi" ::/EFI/BOOT/grub-b.efi
mcopy -i "$STAGE/esp.img" "$STAGE/grubenv" ::/EFI/BOOT/grubenv
mcopy -i "$STAGE/esp.img" "$OUT/bzImage" ::/bzImage

log "creating slot images (${SLOT_MB}M each, state ${STATE_MB}M)"
truncate -s "${SLOT_MB}M" "$STAGE/slot-a.img"
mkfs.ext4 -q -F -L harnessos-a -d "$OUT/rootfs-a" "$STAGE/slot-a.img"
truncate -s "${SLOT_MB}M" "$STAGE/slot-b.img"
mkfs.ext4 -q -F -L harnessos-b -d "$OUT/rootfs-b" "$STAGE/slot-b.img"
truncate -s "${STATE_MB}M" "$STAGE/state.img"
mkfs.ext4 -q -F -L harnessos-state -d "$OUT/state-stage" "$STAGE/state.img"
truncate -s "${BOOT_MB}M" "$STAGE/boot.img"
mkfs.ext2 -q -F -L harnessos-boot "$STAGE/boot.img"
mkdir -p "$OUT/work-stage"
[ -f "$OUT/work-stage/ok.txt" ] || printf 'hello from HarnessOS work
' > "$OUT/work-stage/ok.txt"
chmod 0644 "$OUT/work-stage/ok.txt"
truncate -s "${WORK_MB}M" "$STAGE/work.img"
mkfs.ext4 -q -F -L harnessos-work -d "$OUT/work-stage" "$STAGE/work.img"

log "assembling GPT disk (${TOTAL_MB}M)"
rm -f "$DISK"
truncate -s "${TOTAL_MB}M" "$DISK"
sgdisk -Z "$DISK" >/dev/null
# 2048-sector (1 MiB) alignment; sizes in 512-byte sectors.
SLOT_SEC=$((SLOT_MB * 2048))
ESP_START=2048
ESP_END=$((ESP_START + ESP_MB * 2048 - 1))
A_START=$((ESP_END + 1))
A_END=$((A_START + SLOT_SEC - 1))
B_START=$((A_END + 1))
B_END=$((B_START + SLOT_SEC - 1))
S_START=$((B_END + 1))
S_END=$((S_START + STATE_MB * 2048 - 1))
T_START=$((S_END + 1))
T_END=$((T_START + BOOT_MB * 2048 - 1))
W_START=$((T_END + 1))
W_END=$((W_START + WORK_MB * 2048 - 1))
sgdisk -a 2048 \
    -n "1:${ESP_START}:${ESP_END}" -t 1:ef00 -c 1:"ESP" \
    -n "2:${A_START}:${A_END}" -t 2:8300 -c 2:"HarnessOS A" \
    -n "3:${B_START}:${B_END}" -t 3:8300 -c 3:"HarnessOS B" \
    -n "4:${S_START}:${S_END}" -t 4:8300 -c 4:"HarnessOS state" \
    -n "5:${T_START}:${T_END}" -t 5:8300 -c 5:"HarnessOS boot-state" \
    -n "6:${W_START}:${W_END}" -t 6:8300 -c 6:"HarnessOS work" \
    "$DISK" >/dev/null

dd if="$STAGE/esp.img" of="$DISK" bs=1M seek=1 conv=notrunc status=none
dd if="$STAGE/slot-a.img" of="$DISK" bs=1M seek=$((1 + ESP_MB)) conv=notrunc status=none
dd if="$STAGE/slot-b.img" of="$DISK" bs=1M seek=$((1 + ESP_MB + SLOT_MB)) conv=notrunc status=none
dd if="$STAGE/state.img" of="$DISK" bs=1M seek=$((1 + ESP_MB + SLOT_MB + SLOT_MB)) conv=notrunc status=none
dd if="$STAGE/boot.img" of="$DISK" bs=1M seek=$((1 + ESP_MB + SLOT_MB + SLOT_MB + STATE_MB)) conv=notrunc status=none
dd if="$STAGE/work.img" of="$DISK" bs=1M seek=$((1 + ESP_MB + SLOT_MB + SLOT_MB + STATE_MB + BOOT_MB)) conv=notrunc status=none

sgdisk -v "$DISK" | tail -2
log "disk: $DISK (${TOTAL_MB}M, GPT: ESP + slots + state + boot-state + work)"
