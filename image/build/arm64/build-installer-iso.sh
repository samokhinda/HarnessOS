#!/usr/bin/env bash
# Build the ARM64 UEFI installer ISO (initramfs + payload).
#
# Payload: Image, models.img, rootfs-a/b, state-stage, installed GRUB config.
# Env: AUTO=1 (unattended install), ISO_PATH, OUT_ARM.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

require_linux
need_cmd grub-mkrescue
need_cmd xorriso
need_cmd cpio
need_cmd gzip

OUT="$OUT_ARM"
ISO="${ISO_PATH:-$OUT/installer-arm64.iso}"
STAGE="$OUT/iso-stage"
INITRD="$STAGE/initramfs"
ISODIR="$STAGE/iso"
AUTO="${AUTO:-0}"
if [ "$AUTO" = "1" ]; then
    CONSOLE="ttyAMA0"
else
    CONSOLE="tty0 console=ttyAMA0"
fi
FONT="${CONSOLE_FONT:-$REPO_ROOT/image/consolefonts/CyrSlav-Terminus16.psf.gz}"
INSTALLER="$BUILD_DIR/arm64-installer/aarch64-unknown-linux-gnu/release/harness-install"

[ -x "$INSTALLER" ] || die "missing $INSTALLER (run build-installer.sh)"
[ -f "$OUT/Image" ] || die "missing $OUT/Image"
[ -f "$OUT/models.img" ] || die "missing $OUT/models.img"
for dir in rootfs-a rootfs-b state-stage; do
    [ -d "$OUT/$dir" ] || die "missing $OUT/$dir (run build-slots.sh)"
done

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

for bin in dialog bash mcopy mmd sgdisk mkfs.vfat mkfs.ext4 grub-mkstandalone \
           grub-mkimage grub-editenv curl sha256sum truncate sync dd blockdev; do
    path="$(command -v "$bin" || true)"
    [ -n "$path" ] || die "missing $bin in the build container"
    copy_bin "$path"
done
if command -v setfont >/dev/null 2>&1; then
    copy_bin "$(command -v setfont)"
fi
if [ -f "$FONT" ]; then
    install -Dm0644 "$FONT" "$INITRD/usr/share/consolefonts/CyrSlav-Terminus16.psf.gz"
fi
install -m 0755 "$INSTALLER" "$INITRD/usr/bin/harness-install"
install -m 0755 "$REPO_ROOT/installer/tui.sh" "$INITRD/usr/bin/tui.sh"
ln -sf /usr/bin/bash "$INITRD/bin/bash"

mkdir -p "$INITRD/usr/lib/grub"
cp -a /usr/lib/grub/arm64-efi "$INITRD/usr/lib/grub/"
for dir in /usr/lib/aarch64-linux-gnu/gconv /usr/lib/locale/C.utf8; do
    [ -d "$dir" ] || continue
    mkdir -p "$INITRD$(dirname "$dir")"
    cp -a "$dir" "$INITRD$dir"
done
[ -f /etc/ssl/certs/ca-certificates.crt ] && install -Dm0644 /etc/ssl/certs/ca-certificates.crt "$INITRD/etc/ssl/certs/ca-certificates.crt"
[ -f /etc/mke2fs.conf ] && install -m 0644 /etc/mke2fs.conf "$INITRD/etc/mke2fs.conf"
[ -f /etc/mtools.conf ] && install -m 0644 /etc/mtools.conf "$INITRD/etc/mtools.conf"
for term in l/linux x/xterm x/xterm-256color; do
    [ -f "/usr/share/terminfo/$term" ] || continue
    install -Dm0644 "/usr/share/terminfo/$term" "$INITRD/usr/share/terminfo/$term"
done
printf 'root:x:0:0:root:/root:/bin/bash\n' > "$INITRD/etc/passwd"
printf 'root:x:0:\n' > "$INITRD/etc/group"

cat > "$INITRD/init" <<'INIT'
#!/bin/sh
mount -t proc proc /proc 2>/dev/null
mount -t sysfs sys /sys 2>/dev/null
mount -t devtmpfs dev /dev 2>/dev/null
export PATH=/bin:/sbin:/usr/bin:/usr/sbin
export TERM="${TERM:-vt100}"
export LANG="${LANG:-C.utf8}"
export LC_ALL="${LC_ALL:-C.utf8}"
setfont /usr/share/consolefonts/CyrSlav-Terminus16.psf.gz 2>/dev/null || true
mkdir -p /cdrom /tmp /media
PAYLOAD=/cdrom/payload
for dev in /dev/sr* /dev/sd* /dev/vd* /dev/nvme*; do
    [ -b "$dev" ] || continue
    mkdir -p /cdrom
    if mount -t iso9660 -o ro "$dev" /cdrom 2>/dev/null; then
        if [ -f "$PAYLOAD/Image" ]; then
            echo "HARNESSOS_INSTALLER: ISO mounted from $dev"
            break
        fi
        umount /cdrom 2>/dev/null || true
    fi
done
if [ ! -f "$PAYLOAD/Image" ]; then
    # USB media layout: payload lives on an ext4 partition of the boot disk.
    umount /cdrom 2>/dev/null || true
    for dev in /dev/vd*[0-9]* /dev/sd*[0-9]*; do
        [ -b "$dev" ] || continue
        if mount -t ext4 -o ro "$dev" /cdrom 2>/dev/null; then
            if [ -f /cdrom/Image ]; then
                PAYLOAD=/cdrom
            fi
            if [ -f "$PAYLOAD/Image" ]; then
                echo "HARNESSOS_INSTALLER: payload mounted from $dev"
                break
            fi
            umount /cdrom 2>/dev/null || true
        fi
    done
fi
if [ ! -f "$PAYLOAD/Image" ]; then
    echo "HARNESSOS_INSTALLER: payload not found"
    ls -la /cdrom 2>&1 | head -20
fi
for iface in /sys/class/net/*; do
    name=$(basename "$iface")
    [ "$name" = "lo" ] && continue
    ip link set "$name" up 2>/dev/null || true
    udhcpc -i "$name" -n -q -t 5 >/dev/null 2>&1 || true
done

TARGET="${HARNESS_TARGET:-$(sed -n 's/.*harnessos.installer.target=\([^ ]*\).*/\1/p' /proc/cmdline)}"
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
        --esp-mb 64 --slot-mb 768 --state-mb 128 \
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
    dmesg -n 1 2>/dev/null || true
    # UTM/QEMU graphical console: use the EFI/virtio framebuffer when present;
    # otherwise keep the inherited serial console (headless tests).
    if [ -e /sys/class/graphics/fb0 ] && [ -c /dev/tty0 ]; then
        export TERM=linux
        exec </dev/tty0 >/dev/tty0 2>&1
    fi
    /usr/bin/tui.sh /payload
    echo "HARNESSOS_INSTALLER: installer exited; rescue shell (poweroff -f)"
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
menuentry "Install HarnessOS (ARM64)" {
    linux /boot/Image console=${CONSOLE} logo.nologo rdinit=/init harnessos.installer.auto=${AUTO}
    initrd /boot/initrd.img
}
GRUB

cp "$OUT/Image" "$ISODIR/boot/Image"
( cd "$INITRD" && find . -print0 | cpio --null -o --format=newc 2>/dev/null | gzip -9 ) > "$ISODIR/boot/initrd.img"
cp "$OUT/Image" "$OUT/HarnessBoot.efi" "$OUT/models.img" "$ISODIR/payload/"
cp -a "$OUT/rootfs-a" "$OUT/rootfs-b" "$OUT/state-stage" "$ISODIR/payload/"
cp "$REPO_ROOT/image/grub/grub.cfg.arm64" "$ISODIR/payload/grub.cfg"
cp "$REPO_ROOT/installer/models.tsv" "$ISODIR/payload/models.tsv"
cp "$REPO_ROOT/image/llmgw/default.json" "$ISODIR/payload/llmgw.json"

mkdir -p "$(dirname "$ISO")"
grub-mkrescue -o "$ISO" "$ISODIR" >/dev/null 2>&1 || die "grub-mkrescue failed"
log "installer iso: $ISO ($(du -h "$ISO" | cut -f1), auto=$AUTO)"
