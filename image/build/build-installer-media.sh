#!/usr/bin/env bash
# Build a bootable UEFI installer disk (GPT: ESP + installer rootfs + payload).
# Installer rootfs is a plain ext4 with busybox/dialog/installer/tools; payload
# holds bzImage, rootfs-a/b, state-stage, models.img and target grub.cfg.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
require_linux
for tool in sgdisk mkfs.vfat mkfs.ext4 mcopy mmd grub-mkstandalone grub-editenv;
do need_cmd "$tool"; done

OUT="$OUT_DIR"
MEDIA="$OUT/installer.img"
STAGE="$OUT/installer-stage"
ROOTFS="$STAGE/rootfs"
ESP_MB=128
ROOT_MB=1024
PAYLOAD_MB=768
TOTAL_MB=$((1 + ESP_MB + ROOT_MB + PAYLOAD_MB + 1))
[ -x "$REPO_ROOT/target/release/harness-install" ] || die "missing harness-install (make installer)"
[ -f "$OUT/bzImage" ] || die "missing bzImage"
[ -d "$OUT/rootfs-a" ] && [ -d "$OUT/rootfs-b" ] && [ -d "$OUT/state-stage" ] || die "missing installed artifacts"

rm -rf "$STAGE"
mkdir -p "$ROOTFS"/{bin,sbin,etc,proc,sys,dev,run,tmp,payload,usr/bin,usr/sbin,usr/lib,var}
chmod 1777 "$ROOTFS/tmp"

copy_bin() {
    local bin="$1"
    [ -e "$bin" ] || die "missing $bin"
    install -Dm0755 "$bin" "$ROOTFS$bin"
    while read -r lib; do
        [ -n "$lib" ] || continue
        [ -f "$lib" ] || continue
        local dest="$ROOTFS$lib"
        [ -f "$dest" ] && continue
        mkdir -p "$(dirname "$dest")"
        cp -L "$lib" "$dest"
    done < <(ldd "$bin" 2>/dev/null | awk '/=> \//{print $3} /^[[:space:]]*\/.*ld-linux/{print $1}')
}

install -m 0755 /bin/busybox "$ROOTFS/bin/busybox"
for applet in $("$ROOTFS/bin/busybox" --list); do
    [ "$applet" = "busybox" ] && continue
    ln -sf busybox "$ROOTFS/bin/$applet"
done
ln -sf /bin/busybox "$ROOTFS/bin/sh"

for bin in /usr/bin/dialog /usr/bin/bash /usr/bin/mcopy /usr/bin/mmd \
           /usr/sbin/sgdisk /usr/sbin/mkfs.vfat /usr/sbin/mkfs.ext4 \
           /usr/bin/grub-mkstandalone /usr/bin/grub-mkimage /usr/bin/grub-editenv \
           /usr/bin/curl /usr/bin/sha256sum /usr/bin/truncate /usr/bin/sync \
           /usr/bin/dd /usr/sbin/blockdev; do
    copy_bin "$bin"
done
install -m 0755 "$REPO_ROOT/target/release/harness-install" "$ROOTFS/usr/bin/harness-install"
install -m 0755 "$REPO_ROOT/installer/tui.sh" "$ROOTFS/usr/bin/tui.sh"
install -d "$ROOTFS/bin"
ln -sf /usr/bin/bash "$ROOTFS/bin/bash"

mkdir -p "$ROOTFS/usr/lib/x86_64-linux-gnu"
[ -d /usr/lib/x86_64-linux-gnu/gconv ] && cp -a /usr/lib/x86_64-linux-gnu/gconv "$ROOTFS/usr/lib/x86_64-linux-gnu/"

mkdir -p "$ROOTFS/usr/lib/grub"
cp -a /usr/lib/grub/x86_64-efi "$ROOTFS/usr/lib/grub/"
[ -f /etc/ssl/certs/ca-certificates.crt ] && install -Dm0644 /etc/ssl/certs/ca-certificates.crt "$ROOTFS/etc/ssl/certs/ca-certificates.crt"
[ -f /etc/mke2fs.conf ] && install -m 0644 /etc/mke2fs.conf "$ROOTFS/etc/mke2fs.conf"
[ -f /etc/mtools.conf ] && install -m 0644 /etc/mtools.conf "$ROOTFS/etc/mtools.conf"
for term in l/linux x/xterm; do
    [ -f "/usr/share/terminfo/$term" ] || continue
    install -Dm0644 "/usr/share/terminfo/$term" "$ROOTFS/usr/share/terminfo/$term"
done

cat > "$ROOTFS/etc/hostname" <<'HOST'
harnessos-installer
HOST
printf 'root:x:0:0:root:/root:/bin/bash\n' > "$ROOTFS/etc/passwd"
printf 'root:x:0:\n' > "$ROOTFS/etc/group"
cat > "$ROOTFS/etc/udhcpc.script" <<'UDHCPC'
#!/bin/sh
case "$1" in
    deconfig)
        /bin/busybox ip addr flush dev "$interface" 2>/dev/null
        /bin/busybox ip link set "$interface" up
        ;;
    bound|renew)
        /bin/busybox ip addr add "$ip/$mask" dev "$interface"
        /bin/busybox ip route add default via "$router" dev "$interface"
        printf 'nameserver %s\n' $dns > /etc/resolv.conf
        ;;
esac
UDHCPC
chmod 0755 "$ROOTFS/etc/udhcpc.script"

cat > "$ROOTFS/init" <<'INIT'
#!/bin/sh
mount -t proc proc /proc 2>/dev/null
mount -t sysfs sys /sys 2>/dev/null
mount -t devtmpfs dev /dev 2>/dev/null
export PATH=/bin:/sbin:/usr/bin:/usr/sbin
export TERM="${TERM:-linux}"
export LANG="${LANG:-C.utf8}"
export LC_ALL="${LC_ALL:-C.utf8}"
export TERMINFO=/usr/share/terminfo
mkdir -p /payload /tmp /run
for dev in /dev/vda3 /dev/sda3 /dev/vdb3; do
    if [ -b "$dev" ] && mount -t ext4 "$dev" /payload 2>/dev/null; then
        break
    fi
done
# Best-effort DHCP for model/provider downloads.
ip link set eth0 up 2>/dev/null || true
if [ -x /etc/udhcpc.script ]; then
    udhcpc -i eth0 -n -q -t 3 -s /etc/udhcpc.script >/dev/null 2>&1 || true
fi
if grep -q 'harnessos.installer.auto=1' /proc/cmdline; then
    /usr/bin/harness-install --target /dev/vdb --artifacts /payload \
        --grub-cfg /payload/grub.cfg --llmgw-default /payload/llmgw.json \
        --yes --force --smoke > /tmp/install.log 2>&1
    status=$?
    cat /tmp/install.log
    echo "HARNESSOS_INSTALLER: auto status=$status"
    poweroff -f
else
    export HARNESS_INSTALL=/usr/bin/harness-install
    export ARTIFACTS=/payload
    export LLMGW_DEFAULT=/payload/llmgw.json
    export GRUB_CFG=/payload/grub.cfg
    # Keep kernel printk out of the dialog screen; logs stay in dmesg.
    dmesg -n 1 2>/dev/null || echo 1 > /proc/sys/kernel/printk 2>/dev/null || true
    /usr/bin/tui.sh /payload
    dmesg -n 7 2>/dev/null || echo 7 > /proc/sys/kernel/printk 2>/dev/null || true
    echo "HARNESSOS_INSTALLER: installer exited; rescue shell (poweroff -f to stop)"
    exec /bin/sh
    poweroff -f
fi
INIT
chmod 0755 "$ROOTFS/init"

mkdir -p "$STAGE/payload"
cp "$OUT/bzImage" "$OUT/HarnessBoot.efi" "$OUT/models.img" "$STAGE/payload/"
cp -a "$OUT/rootfs-a" "$OUT/rootfs-b" "$OUT/state-stage" "$STAGE/payload/"
cp "$REPO_ROOT/image/grub/grub.cfg" "$STAGE/payload/grub.cfg"
cp "$REPO_ROOT/installer/models.tsv" "$STAGE/payload/models.tsv"
cp "$REPO_ROOT/image/llmgw/default.json" "$STAGE/payload/llmgw.json"

log "building installer GRUB EFI"
grub-mkstandalone -O x86_64-efi -o "$STAGE/BOOTX64.EFI" \
    --modules="part_gpt fat ext2 normal linux configfile search loadenv serial terminal test eval echo true" \
    --locales="" --fonts="" --themes="" \
    "boot/grub/grub.cfg=$REPO_ROOT/image/grub/installer.cfg"

log "creating installer images"
truncate -s "${ESP_MB}M" "$STAGE/esp.img"
mkfs.vfat -F 32 -n HARNESSOSI "$STAGE/esp.img"
mmd -i "$STAGE/esp.img" ::/EFI ::/EFI/BOOT
mcopy -i "$STAGE/esp.img" "$STAGE/BOOTX64.EFI" ::/EFI/BOOT/BOOTX64.EFI
mcopy -i "$STAGE/esp.img" "$REPO_ROOT/image/grub/installer.cfg" ::/EFI/BOOT/grub.cfg
mcopy -i "$STAGE/esp.img" "$OUT/bzImage" ::/bzImage
[ "${AUTO:-0}" = "1" ] && { printf '1\n' > "$STAGE/AUTO"; mcopy -i "$STAGE/esp.img" "$STAGE/AUTO" ::/AUTO; }

truncate -s "${ROOT_MB}M" "$STAGE/rootfs.img"
mkfs.ext4 -q -F -L harnessos-installer -d "$ROOTFS" "$STAGE/rootfs.img"
truncate -s "${PAYLOAD_MB}M" "$STAGE/payload.img"
mkfs.ext4 -q -F -L harnessos-payload -d "$STAGE/payload" "$STAGE/payload.img"

log "assembling installer GPT (${TOTAL_MB}M)"
rm -f "$MEDIA"
truncate -s "${TOTAL_MB}M" "$MEDIA"
sgdisk -Z "$MEDIA" >/dev/null
sgdisk -a 2048 \
    -n 1:2048:$((2048 + ESP_MB * 2048 - 1)) -t 1:ef00 -c 1:"ESP" \
    -n 2:$((2048 + ESP_MB * 2048)):$((2048 + (ESP_MB + ROOT_MB) * 2048 - 1)) -t 2:8300 -c 2:"Installer root" \
    -n 3:$((2048 + (ESP_MB + ROOT_MB) * 2048)):$((2048 + (ESP_MB + ROOT_MB + PAYLOAD_MB) * 2048 - 1)) -t 3:8300 -c 3:"Payload" \
    "$MEDIA" >/dev/null
dd if="$STAGE/esp.img" of="$MEDIA" bs=1M seek=1 conv=notrunc status=none
dd if="$STAGE/rootfs.img" of="$MEDIA" bs=1M seek=$((1 + ESP_MB)) conv=notrunc status=none
dd if="$STAGE/payload.img" of="$MEDIA" bs=1M seek=$((1 + ESP_MB + ROOT_MB)) conv=notrunc status=none
log "installer media: $MEDIA"
