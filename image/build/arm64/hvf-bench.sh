#!/usr/bin/env bash
# Boot the ARM64 kernel + initramfs + model layer under HVF (macOS) and run
# llama-bench. This is the stage-0 speed probe: no rootfs, no pid1, no agents.
#
# Requires: qemu-system-aarch64 with HVF (brew install qemu / UTM's qemu).
# Env: MEM=4G, SMP=4, MODEL_IMG, TIMEOUT=600.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"

OUT="$REPO_ROOT/image/out-arm64"
KERNEL="$OUT/Image"
INITRD="$OUT/initramfs.cpio.gz"
MODEL_IMG="${MODEL_IMG:-$REPO_ROOT/image/out/models.img}"
LOG="$OUT/hvf-bench.log"
MEM="${MEM:-4G}"
SMP="${SMP:-4}"
TIMEOUT="${TIMEOUT:-600}"

need_cmd qemu-system-aarch64
[ -f "$KERNEL" ] || die "missing $KERNEL (run arm64-kernel)"
[ -f "$INITRD" ] || die "missing $INITRD (run arm64-initramfs)"
[ -f "$MODEL_IMG" ] || die "missing model layer: $MODEL_IMG"

case "$(uname -s)" in
    Darwin)
        [ "$(sysctl -n kern.hv_support 2>/dev/null || echo 0)" = "1" ] \
            || die "Hypervisor.framework is not available"
        ACCEL=(-accel hvf -cpu host)
        ;;
    Linux)
        [ -w /dev/kvm ] || die "no /dev/kvm on this host (HVF probe is for macOS)"
        ACCEL=(-enable-kvm -cpu host)
        ;;
    *) die "unsupported host: $(uname -s)" ;;
esac

mkdir -p "$OUT"
log "HVF bench: $(uname -m), $MEM, ${SMP} vCPU"
set +e
timeout "$TIMEOUT" qemu-system-aarch64 \
    -M virt -m "$MEM" -smp "$SMP" \
    "${ACCEL[@]}" \
    -kernel "$KERNEL" \
    -initrd "$INITRD" \
    -append "console=ttyAMA0 rdinit=/init" \
    -drive "file=$MODEL_IMG,if=virtio,format=raw,readonly=on" \
    -nographic -no-reboot >"$LOG" 2>&1
status=$?
set -e

if grep -q "HARNESSOS_HVF: MOUNT_FAIL" "$LOG"; then
    tail -n 40 "$LOG" >&2
    die "model disk mount failed inside the guest"
fi
if ! grep -q "HARNESSOS_HVF: bench done" "$LOG"; then
    tail -n 60 "$LOG" >&2
    die "bench did not finish (qemu status $status); log: $LOG"
fi

log "results:"
grep -E "^\| *qwen|^HARNESSOS_HVF|model size|prompt|gen " "$LOG" | tail -n 12 || tail -n 30 "$LOG"
log "log: $LOG"
