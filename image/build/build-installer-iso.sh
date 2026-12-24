#!/usr/bin/env bash
# Build a UEFI bootable ISO installer: initramfs with TUI/installer + payload
# (rootfs-a/b, state-stage, models.img) on the ISO9660 filesystem.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
require_linux
for tool in grub-mkrescue xorriso cpio gzip; do need_cmd "$tool"; done

OUT="$OUT_DIR"
ISO="${ISO_PATH:-$OUT/installer.iso}"
STAGE="$OUT/iso-stage"
INITRD="$STAGE/initramfs"
ISODIR="$STAGE/iso"
AUTO="${AUTO:-0}"
if [ "$AUTO" = "1" ]; then
    CONSOLE="tty0 console=ttyS0"
else
    CONSOLE="tty0"
fi

[ -x "$REPO_ROOT/target/release/harness-install" ] || die "missing harness-install (make installer)"
[ -f "$OUT/bzImage" ] || die "missing bzImage"
[ -d "$OUT/rootfs-a" ] && [ -d "$OUT/rootfs-b" ] && [ -d "$OUT/state-stage" ] || die "missing install artifacts"

rm -rf "$STAGE"
mkdir -p "$INITRD"/{bin,sbin,etc,proc,sys,dev,run,tmp,payload,usr/bin,usr/sbin,usr/lib,var} \
         "$ISODIR"/{boot/grub,payload}
chmod 1777 "$INITRD/tmp"

copy_bin() {
    local bin="$1"
    [ -e "$bin" ] || die "missing $bin"
    install -Dm0755 "$bin" "$INITRD$bin"
    while read -r lib; do
        [ -n "$lib" ] || continue
        [ -f "$lib" ] || continue
        local dest="$INITRD$lib"
        [ -f "$dest" ] && continue
        mkdir -p "$(dirname "$dest")"
        cp -L "$lib" "$dest"
    done < <(ldd "$bin" 2>/dev/null | awk '/=> \//{print $3} /^[[:space:]]*\/.*ld-linux/{print $1}')
}

install -m 0755 /bin/busybox "$INITRD/bin/busybox"
for applet in $("$INITRD/bin/busybox" --list); do
    [ "$applet" = "busybox" ] && continue
    ln -sf busybox "$INITRD/bin/$applet"
done
ln -sf /bin/busybox "$INITRD/bin/sh"
for bin in /usr/bin/dialog /usr/bin/bash /usr/bin/mcopy /usr/bin/mmd \
           /usr/sbin/sgdisk /usr/sbin/mkfs.vfat /usr/sbin/mkfs.ext4 \
           /usr/bin/grub-mkstandalone /usr/bin/grub-mkimage /usr/bin/grub-editenv \
           /usr/bin/curl /usr/bin/sha256sum /usr/bin/truncate /usr/bin/sync \
           /usr/bin/dd /usr/sbin/blockdev; do
    copy_bin "$bin"
done
# setfont is optional: init falls back to the default VGA font without it.
if [ -x /bin/setfont ]; then
    copy_bin /bin/setfont
else
    warn "setfont missing (install kbd): Cyrillic console font disabled"
fi
install -m 0755 "$REPO_ROOT/target/release/harness-install" "$INITRD/usr/bin/harness-install"
install -m 0755 "$REPO_ROOT/installer/tui.sh" "$INITRD/usr/bin/tui.sh"
ln -sf /usr/bin/bash "$INITRD/bin/bash"
mkdir -p "$INITRD/usr/lib/grub" "$INITRD/usr/lib/x86_64-linux-gnu"
[ -d /usr/lib/x86_64-linux-gnu/gconv ] && cp -a /usr/lib/x86_64-linux-gnu/gconv "$INITRD/usr/lib/x86_64-linux-gnu/"
cp -a /usr/lib/grub/x86_64-efi "$INITRD/usr/lib/grub/"
[ -d /usr/lib/locale/C.utf8 ] && mkdir -p "$INITRD/usr/lib/locale" && cp -a /usr/lib/locale/C.utf8 "$INITRD/usr/lib/locale/"
[ -f /etc/ssl/certs/ca-certificates.crt ] && install -Dm0644 /etc/ssl/certs/ca-certificates.crt "$INITRD/etc/ssl/certs/ca-certificates.crt"
[ -f /etc/mke2fs.conf ] && install -m 0644 /etc/mke2fs.conf "$INITRD/etc/mke2fs.conf"
[ -f /etc/mtools.conf ] && install -m 0644 /etc/mtools.conf "$INITRD/etc/mtools.conf"
mkdir -p "$INITRD/usr/share/consolefonts"
[ -f /usr/share/consolefonts/CyrSlav-Terminus16.psf.gz ] && \
    cp /usr/share/consolefonts/CyrSlav-Terminus16.psf.gz "$INITRD/usr/share/consolefonts/"
for term in l/linux x/xterm; do
    [ -f "/usr/share/terminfo/$term" ] || continue
    install -Dm0644 "/usr/share/terminfo/$term" "$INITRD/usr/share/terminfo/$term"
done
printf 'root:x:0:0:root:/root:/bin/bash\n' > "$INITRD/etc/passwd"
printf 'root:x:0:\n' > "$INITRD/etc/group"
cat > "$INITRD/etc/udhcpc.script" <<'UDHCPC'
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
chmod 0755 "$INITRD/etc/udhcpc.script"

cat > "$INITRD/init" <<'INIT'
#!/bin/sh
mount -t proc proc /proc 2>/dev/null
mount -t sysfs sys /sys 2>/dev/null
mount -t devtmpfs dev /dev 2>/dev/null
export PATH=/bin:/sbin:/usr/bin:/usr/sbin
export TERM="${TERM:-linux}"
export LANG="${LANG:-C.utf8}"
export LC_ALL="${LC_ALL:-C.utf8}"
export TERMINFO=/usr/share/terminfo
setfont /usr/share/consolefonts/CyrSlav-Terminus16.psf.gz 2>/dev/null || true
mkdir -p /cdrom /tmp
PAYLOAD=/cdrom/payload
for dev in /dev/sr* /dev/sd* /dev/vd*; do
    [ -b "$dev" ] || continue
    mkdir -p /cdrom
    if mount -t iso9660 -o ro "$dev" /cdrom 2>/dev/null; then
        if [ -f "$PAYLOAD/bzImage" ]; then
            echo "HARNESSOS_INSTALLER: installer ISO mounted from $dev"
            break
        fi
        umount /cdrom 2>/dev/null || true
    fi
done
if [ ! -f "$PAYLOAD/bzImage" ]; then
    echo "HARNESSOS_INSTALLER: installer payload not found on any CD"
    ls -la /cdrom 2>&1 | head -20
fi
if [ -x /etc/udhcpc.script ]; then
    for iface in /sys/class/net/*; do
        name=$(basename "$iface")
        [ "$name" = "lo" ] && continue
        ip link set "$name" up 2>/dev/null || true
        echo "HARNESSOS_INSTALLER: network interface $name"
        udhcpc -i "$name" -n -q -t 5 -s /etc/udhcpc.script >/dev/null 2>&1 || true
        ip -4 addr show dev "$name" 2>/dev/null | tail -n +2
    done
    if ip route 2>/dev/null | grep -q '^default'; then
        echo "HARNESSOS_INSTALLER: network ok (default route present)"
    else
        echo "HARNESSOS_INSTALLER: network unavailable (no default route)"
    fi
fi
# Mount external USB/media partitions read-only for an offline GGUF file.
mkdir -p /media
usb_idx=0
for dev in /dev/sd*[0-9]* /dev/vd*[0-9]* /dev/nvme*n*p[0-9]*; do
    [ -b "$dev" ] || continue
    base=$(basename "$dev")
    base="${base%%[0-9]*}"
    usb_link=$(readlink -f "/sys/block/$base/device" 2>/dev/null || true)
    case "$usb_link" in *usb*) ;; *) continue ;; esac
    dir="/media/usb$usb_idx"
    mkdir -p "$dir"
    for fs in vfat exfat ext4; do
        if mount -t "$fs" -o ro "$dev" "$dir" 2>/dev/null; then
            echo "HARNESSOS_INSTALLER: USB/media $dev mounted at $dir ($fs)"
            usb_idx=$((usb_idx + 1))
            break
        fi
    done
done

TARGET="${HARNESS_TARGET:-}"
if [ -z "$TARGET" ]; then
    for d in /sys/block/*; do
        name=$(basename "$d")
        case "$name" in sr*|loop*|ram*|zram*) continue ;; esac
        [ "$(cat "/sys/block/$name/ro" 2>/dev/null || echo 0)" = "1" ] && continue
        TARGET="/dev/$name"; break
    done
fi
if [ -z "$TARGET" ]; then
    echo "HARNESSOS_INSTALLER: no target disk found"
    poweroff -f
fi
if grep -q 'harnessos.installer.auto=1' /proc/cmdline; then
    /usr/bin/harness-install --target "$TARGET" --artifacts "$PAYLOAD" \
        --grub-cfg "$PAYLOAD/grub.cfg" --llmgw-default "$PAYLOAD/llmgw.json" \
        --yes --force --smoke > /tmp/install.log 2>&1
    status=$?
    cat /tmp/install.log
    echo "HARNESSOS_INSTALLER: auto target=$TARGET status=$status"
    poweroff -f
else
    export HARNESS_INSTALL=/usr/bin/harness-install
    export ARTIFACTS="$PAYLOAD"
    export LLMGW_DEFAULT="$PAYLOAD/llmgw.json"
    export GRUB_CFG="$PAYLOAD/grub.cfg"
    # Keep kernel printk out of the dialog screen; logs stay in dmesg.
    dmesg -n 1 2>/dev/null || echo 1 > /proc/sys/kernel/printk 2>/dev/null || true
    /usr/bin/tui.sh /payload
    dmesg -n 7 2>/dev/null || echo 7 > /proc/sys/kernel/printk 2>/dev/null || true
    echo "HARNESSOS_INSTALLER: installer exited; rescue shell (poweroff -f to stop)"
    exec /bin/sh
fi
INIT
chmod 0755 "$INITRD/init"

cat > "$ISODIR/boot/grub/grub.cfg" <<GRUB
set default=0
set timeout=1
serial --unit=0 --speed=115200
terminal_input console serial
terminal_output console serial
menuentry "Install HarnessOS" {
    linux /boot/bzImage console=${CONSOLE} rdinit=/init harnessos.installer.auto=${AUTO}
    initrd /boot/initrd.img
}
GRUB

cp "$OUT/bzImage" "$ISODIR/boot/bzImage"
( cd "$INITRD" && find . -print0 | cpio --null -o --format=newc 2>/dev/null | gzip -9 ) > "$ISODIR/boot/initrd.img"
cp "$OUT/bzImage" "$OUT/HarnessBoot.efi" "$OUT/models.img" "$ISODIR/payload/"
cp -a "$OUT/rootfs-a" "$OUT/rootfs-b" "$OUT/state-stage" "$ISODIR/payload/"
cp "$REPO_ROOT/image/grub/grub.cfg" "$ISODIR/payload/grub.cfg"
cp "$REPO_ROOT/installer/models.tsv" "$ISODIR/payload/models.tsv"
cp "$REPO_ROOT/image/llmgw/default.json" "$ISODIR/payload/llmgw.json"

mkdir -p "$(dirname "$ISO")"
grub-mkrescue -o "$ISO" "$ISODIR" >/dev/null 2>&1 || die "grub-mkrescue failed"
log "installer iso: $ISO ($(du -h "$ISO" | cut -f1), auto=$AUTO)"
