#!/usr/bin/env bash
# Build a VirtualBox-compatible image from the UEFI GPT release image:
# rewrite the ESP grub.cfg to use SATA root devices (/dev/sda2|sda3).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
require_linux
for tool in dd mcopy; do need_cmd "$tool"; done
OUT="$OUT_DIR"
SRC="$OUT/harnessos.img"
DST="$OUT/harnessos-vbox.img"
[ -f "$SRC" ] || die "missing $SRC (run build-disk.sh)"
cp "$SRC" "$DST"
# The release GPT disk has no model partition (model is a second QEMU disk).
# VirtualBox gets one self-contained disk: append p5 and write models.img.
[ -f "$OUT/models.img" ] || die "missing $OUT/models.img"
MODEL_BYTES=$(stat -c %s "$OUT/models.img")
MODEL_MB=$(( (MODEL_BYTES + 1048575) / 1048576 + 1 ))
START=1445888
END=$(( START + MODEL_MB * 2048 - 1 ))
TOTAL_SECTORS=$(( END + 35 ))
TOTAL_MB=$(( (TOTAL_SECTORS + 2047) / 2048 ))
truncate -s "${TOTAL_MB}M" "$DST"
sgdisk -e "$DST" >/dev/null
sgdisk -a 2048 -n "5:${START}:${END}" -t 5:8300 -c 5:"HarnessOS model" "$DST" >/dev/null
dd if="$OUT/models.img" of="$DST" bs=1M seek=706 conv=notrunc status=none
sgdisk -e "$DST" >/dev/null 2>&1

TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
dd if="$DST" of="$TMP/esp.img" bs=1M skip=1 count=64 status=none
mdel -i "$TMP/esp.img" ::/SMOKE 2>/dev/null || true
mcopy -o -i "$TMP/esp.img" "$REPO_ROOT/image/grub/grub.cfg.vbox" ::/EFI/BOOT/grub.cfg
dd if="$TMP/esp.img" of="$DST" bs=1M seek=1 conv=notrunc status=none
log "vbox image: $DST (SATA root /dev/sda2|sda3)"
