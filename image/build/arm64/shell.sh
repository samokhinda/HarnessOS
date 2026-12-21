#!/usr/bin/env bash
# Interactive ARM64 shell under HVF: arm64 kernel + initramfs (busybox,
# llama-cli) + the model layer. This is a development shell, not the HarnessOS
# console: pid1/harnessd/agentd are not started yet (stage 2-3).
#
# Try inside:
#   uname -m
#   llama-cli -m /models/model.gguf -p "Hello" -n 128 -t 4
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"

OUT="$REPO_ROOT/image/out-arm64"
KERNEL="$OUT/Image"
INITRD="$OUT/initramfs.cpio.gz"
MODEL_IMG="${MODEL_IMG:-$REPO_ROOT/image/out/models.img}"
MEM="${MEM:-4G}"
SMP="${SMP:-4}"

need_cmd qemu-system-aarch64
[ -f "$KERNEL" ] || die "missing $KERNEL (run arm64-kernel)"
[ -f "$INITRD" ] || die "missing $INITRD (run arm64-shell to build it)"
[ -f "$MODEL_IMG" ] || die "missing model layer: $MODEL_IMG"

case "$(uname -s)" in
    Darwin)
        [ "$(sysctl -n kern.hv_support 2>/dev/null || echo 0)" = "1" ] \
            || die "Hypervisor.framework is not available"
        ACCEL=(-accel hvf -cpu host)
        ;;
    Linux)
        [ -w /dev/kvm ] || die "no /dev/kvm on this host"
        ACCEL=(-enable-kvm -cpu host)
        ;;
    *) die "unsupported host: $(uname -s)" ;;
esac

exec qemu-system-aarch64 \
    -M virt -m "$MEM" -smp "$SMP" \
    "${ACCEL[@]}" \
    -kernel "$KERNEL" \
    -initrd "$INITRD" \
    -append "console=ttyAMA0 rdinit=/init" \
    -drive "file=$MODEL_IMG,if=virtio,format=raw,readonly=on" \
    -nographic -no-reboot
