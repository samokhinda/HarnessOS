#!/usr/bin/env bash
# Build a minimal ARM64 initramfs: busybox + llama-bench + benchmark init.
#
# This is the "no full port" path: an arm64 kernel + initramfs + the existing
# model layer, booted under HVF. It measures real ARM64/NEON inference speed
# without rootfs, pid1 or the agent stack.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

require_linux
BUSYBOX="$OUT_ARM/armroot/bin/busybox"
LLAMA="$OUT_ARM/llama/llama-bench"
LLAMA_CLI="$OUT_ARM/llama/llama-cli"
LLAMA_SIMPLE="$OUT_ARM/llama/llama-simple"
SHELL_MODE="${SHELL:-0}"
STAGE="$OUT_ARM/initramfs"
OUT="$OUT_ARM/initramfs.cpio.gz"

[ -x "$BUSYBOX" ] || die "missing $BUSYBOX (run build-userland.sh)"
[ -x "$LLAMA" ] || die "missing $LLAMA (run build-llama.sh)"

rm -rf "$STAGE"
mkdir -p "$STAGE/bin" "$STAGE/lib" "$STAGE/models" "$STAGE/proc" "$STAGE/sys" "$STAGE/dev"
cp "$BUSYBOX" "$STAGE/bin/busybox"
cp "$LLAMA" "$STAGE/bin/llama-bench"
[ -x "$LLAMA_CLI" ] && cp "$LLAMA_CLI" "$STAGE/bin/llama-cli"
[ -x "$LLAMA_SIMPLE" ] && cp "$LLAMA_SIMPLE" "$STAGE/bin/llama-simple"

# Dynamic llama-bench: place the loader and libs where the ELF expects them.
if ! file "$STAGE/bin/llama-bench" | grep -q "statically linked"; then
    loader_path="$("${CC}" -print-file-name=ld-linux-aarch64.so.1)"
    [ -f "$loader_path" ] && cp "$loader_path" "$STAGE/lib/ld-linux-aarch64.so.1" || true
    cp -a "$OUT_ARM/llama/lib/." "$STAGE/lib/" 2>/dev/null || true
fi

cat > "$STAGE/init" <<'INIT'
#!/bin/busybox sh
/bin/busybox --install -s /bin
mount -t proc proc /proc
mount -t sysfs sys /sys
mount -t devtmpfs dev /dev 2>/dev/null || true
mdev -s 2>/dev/null || true
ip link set lo up 2>/dev/null || ifconfig lo 127.0.0.1 up 2>/dev/null || true
i=0
while [ ! -b /dev/vda ] && [ $i -lt 40 ]; do i=$((i+1)); sleep 0.25; done
mkdir -p /models
export LD_LIBRARY_PATH=/lib
if ! mount -t ext4 -o ro,noload /dev/vda /models; then
    echo "HARNESSOS_HVF: MOUNT_FAIL"
    poweroff -f
fi
if [ -x /bin/llama-cli ] && [ "${SHELL_MODE:-0}" = "1" ]; then
    echo ""
    echo "HarnessOS ARM64 shell (HVF, busybox). Model: /models/model.gguf"
    echo "Chat: llama-simple -m /models/model.gguf -p 'Hello' -n 64 -t 4"
    echo "Exit: exit  (then poweroff -f)"
    exec /bin/sh -i
fi
echo "HARNESSOS_HVF: bench start"
/bin/llama-bench -m /models/model.gguf -p 512 -n 128 -t 4 -r 2
rc=$?
echo "HARNESSOS_HVF: bench done rc=$rc"
sync
poweroff -f
INIT
if [ "$SHELL_MODE" = "1" ]; then
    sed -i 's/\${SHELL_MODE:-0}/1/' "$STAGE/init"
fi
chmod 0755 "$STAGE/init"

( cd "$STAGE" && find . -print0 | cpio --null -o -H newc 2>/dev/null | gzip -9 ) > "$OUT"
log "initramfs: $OUT ($(du -h "$OUT" | cut -f1))"
