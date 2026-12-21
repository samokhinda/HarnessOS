#!/usr/bin/env bash
# Boot HarnessOS in QEMU.
#
# Two modes, chosen automatically:
#   * UEFI/GPT: when image/out/harnessos.img is a GPT disk and OVMF is available.
#     GRUB boots the kernel from the ESP; slot/root device is in grub.cfg.
#   * legacy: -kernel bzImage + a single ext4 slot image (pre-B1 artifacts).
#
# Env:
#   MEM=1G, SMP=2       resources
#   ACCEL=auto|kvm|tcg  default: kvm when /dev/kvm is writable, else tcg
#   SMOKE=1             smoke mode (sets the /SMOKE marker on the ESP)
#   UEFI=auto|1|0       force UEFI/legacy (auto: GPT + OVMF present)
#   OVMF_CODE/OVMF_VARS firmware paths
#
# Extra arguments are forwarded to qemu-system-x86_64.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

require_linux
need_cmd qemu-system-x86_64

KERNEL="$OUT_DIR/bzImage"
MODEL_IMG="${HARNESSOS_MODEL_IMG:-$OUT_DIR/models.img}"
STATE_IMG="${HARNESSOS_STATE_IMG:-$OUT_DIR/state.img}"
DISK="${HARNESSOS_DISK:-$OUT_DIR/harnessos.img}"

MEM="${MEM:-2G}"
SMP="${SMP:-2}"
SMOKE="${SMOKE:-0}"
SSH_PORT="${SSH_PORT:-2222}"
UI_PORT="${UI_PORT:-8090}"
HOSTFWD_ADDR="${HOSTFWD_ADDR:-127.0.0.1}"
# A stale QEMU left behind by an aborted gate keeps these ports bound; QEMU then
# only prints a cryptic "Could not set up host forwarding rule" and runs without
# the forward, so fail early with an actionable message instead.
port_busy() { (exec 3<>"/dev/tcp/${HOSTFWD_ADDR}/$1") 2>/dev/null; }
for pair in "SSH_PORT:$SSH_PORT" "UI_PORT:$UI_PORT"; do
    if port_busy "${pair##*:}"; then
        die "${pair%%:*}=${pair##*:} is already in use on ${HOSTFWD_ADDR} (stale QEMU?); pick another port"
    fi
done
FW_CFG_ARGS=()
if [ -n "${LLM_KEY_FILE:-}" ]; then
    FW_CFG_ARGS+=(-fw_cfg "name=opt/harnessos/llm-key-${LLM_KEY_PROFILE:-cloud-openai},file=$LLM_KEY_FILE")
fi
if [ -n "${STATE_KEY_FILE:-}" ]; then
    FW_CFG_ARGS+=(-fw_cfg "name=opt/harnessos/state-key,file=$STATE_KEY_FILE")
fi
# HARNESSOS_VGA=1 adds a virtio GPU for GUI tests while keeping the serial
# console on stdio.
VGA_ARGS=()
if [ "${HARNESSOS_VGA:-0}" = "1" ]; then
    VGA_ARGS=(-device "virtio-vga,xres=${HARNESSOS_VGA_X:-1440},yres=${HARNESSOS_VGA_Y:-900}")
fi
# HARNESSOS_MONITOR selects a unix QEMU monitor socket (screendump in tests).
MONITOR_ARGS=()
if [ -n "${HARNESSOS_MONITOR:-}" ]; then
    MONITOR_ARGS=(-monitor "unix:${HARNESSOS_MONITOR},server=on,wait=off")
fi
MACHINE="${MACHINE:-pc}"
TCG_CPU="${TCG_CPU:-qemu64}"
UEFI="${UEFI:-auto}"

if [ -z "${OVMF_CODE:-}" ]; then
    for candidate in /usr/share/OVMF/OVMF_CODE_4M.fd /usr/share/OVMF/OVMF_CODE.fd; do
        [ -f "$candidate" ] && { OVMF_CODE="$candidate"; break; }
    done
fi
if [ -z "${OVMF_VARS:-}" ]; then
    for candidate in /usr/share/OVMF/OVMF_VARS_4M.fd /usr/share/OVMF/OVMF_VARS.fd; do
        [ -f "$candidate" ] && { OVMF_VARS="$candidate"; break; }
    done
fi

is_gpt=0
if [ -f "$DISK" ] && command -v sgdisk >/dev/null 2>&1 \
    && sgdisk -p "$DISK" >/dev/null 2>&1; then
    is_gpt=1
fi

use_uefi=0
case "$UEFI" in
    1) use_uefi=1 ;;
    auto)
        if [ "$is_gpt" = 1 ] && [ -n "${OVMF_CODE:-}" ] && [ -n "${OVMF_VARS:-}" ]; then
            use_uefi=1
        fi
        ;;
    0) use_uefi=0 ;;
    *) die "UEFI must be auto, 1 or 0" ;;
esac

ACCEL_ARGS=()
if [ "${ACCEL:-auto}" = "kvm" ] \
    || { [ "${ACCEL:-auto}" = "auto" ] && [ -w /dev/kvm ]; }; then
    ACCEL_ARGS=(-enable-kvm -cpu host)
    log "accelerator: kvm"
else
    ACCEL_ARGS=(-accel tcg -cpu "$TCG_CPU")
    log "accelerator: tcg (no KVM; boot will be slower)"
fi

# Set/clear the smoke marker inside the ESP (partition 1, 1..65 MiB).
set_smoke_marker() {
    local smoke="$1"
    local esp flag
    esp="$(mktemp)"
    flag="$(mktemp)"
    dd if="$DISK" of="$esp" bs=1M skip=1 count=64 status=none
    if [ "$smoke" = "1" ]; then
        printf '1\n' > "$flag"
        mcopy -o -i "$esp" "$flag" ::/SMOKE
    elif command -v mdel >/dev/null 2>&1; then
        mdel -i "$esp" ::/SMOKE 2>/dev/null || true
    fi
    dd if="$esp" of="$DISK" bs=1M seek=1 conv=notrunc status=none
    rm -f "$esp" "$flag"
}

if [ "$use_uefi" = 1 ]; then
    [ -f "$DISK" ] || die "GPT disk missing: $DISK (run build-disk.sh)"
    [ -n "${OVMF_CODE:-}" ] && [ -f "$OVMF_CODE" ] || die "OVMF code not found (set OVMF_CODE)"
    [ -n "${OVMF_VARS:-}" ] && [ -f "$OVMF_VARS" ] || die "OVMF vars not found (set OVMF_VARS)"
    if [ "$SMOKE" = "1" ]; then
        need_cmd mcopy
    fi
    set_smoke_marker "$SMOKE"

    NIC_ARGS=(-netdev "user,id=net0,hostfwd=tcp:${HOSTFWD_ADDR}:${SSH_PORT}-:22,hostfwd=tcp:${HOSTFWD_ADDR}:${UI_PORT}-:8090" -device e1000e,netdev=net0)
    DRIVES=(-drive "file=$DISK,if=virtio,format=raw,cache=writethrough")
    if [ -f "$MODEL_IMG" ]; then
        DRIVES+=(-drive "file=$MODEL_IMG,if=virtio,format=raw")
    else
        warn "model layer missing: $MODEL_IMG (LLM will stay unavailable)"
    fi

    # A shared writable NVRAM file corrupts concurrently running QEMUs (ACPI/MP
    # table damage -> guest kernel panic). Each boot gets its own copy.
    VARS_SRC="$OUT_DIR/OVMF_VARS.fd"
    [ -f "$VARS_SRC" ] || cp "$OVMF_VARS" "$VARS_SRC"
    if [ "${HARNESSOS_NVRAM_PERSIST:-0}" = "1" ]; then
        VARS="$OUT_DIR/OVMF_VARS.persist"
        [ -f "$VARS" ] || cp "$VARS_SRC" "$VARS"
    else
        VARS="$(mktemp "${TMPDIR:-/tmp}/harness-ovmf-vars.XXXXXX")"
        cp "$VARS_SRC" "$VARS"
    fi

    log "uefi boot: GPT disk, GRUB default slot (SMOKE=$SMOKE)"
    exec qemu-system-x86_64 \
        -M "$MACHINE" \
        -m "$MEM" \
        -smp "$SMP" \
        "${ACCEL_ARGS[@]}" \
        -drive "if=pflash,format=raw,readonly=on,file=$OVMF_CODE" \
        -drive "if=pflash,format=raw,file=$VARS" \
        "${NIC_ARGS[@]}" \
        "${FW_CFG_ARGS[@]}" \
        "${DRIVES[@]}" \
        "${VGA_ARGS[@]}" \
        "${MONITOR_ARGS[@]}" \
        -nographic \
        -no-reboot \
        "$@"
fi

# ---- legacy direct-kernel boot (pre-B1 artifacts) ----
SLOT="${SLOT:-$(cat "$OUT_DIR/active-slot" 2>/dev/null || true)}"
if [ -n "$SLOT" ] && [ -f "$OUT_DIR/harnessos-$SLOT.img" ]; then
    IMG="$OUT_DIR/harnessos-$SLOT.img"
    log "slot: $SLOT ($IMG)"
else
    IMG="${IMAGE_OUT:-$OUT_DIR/harnessos.img}"
fi

[ -f "$KERNEL" ] || die "kernel missing: $KERNEL (run build-kernel.sh)"
[ -f "$IMG" ] || die "image missing: $IMG (run mkimage.sh or build-slots.sh)"

NIC_ARGS=(-netdev "user,id=net0,hostfwd=tcp:${HOSTFWD_ADDR}:${SSH_PORT}-:22,hostfwd=tcp:${HOSTFWD_ADDR}:${UI_PORT}-:8090" -device e1000e,netdev=net0)
DRIVES=(-drive "file=$IMG,if=virtio,format=raw")
if [ -f "$MODEL_IMG" ]; then
    DRIVES+=(-drive "file=$MODEL_IMG,if=virtio,format=raw")
else
    warn "model layer missing: $MODEL_IMG"
fi
if [ -f "$STATE_IMG" ]; then
    DRIVES+=(-drive "file=$STATE_IMG,if=virtio,format=raw")
else
    warn "state layer missing: $STATE_IMG"
fi

CMDLINE="root=/dev/vda rw console=ttyS0 init=/init harnessos.smoke=$SMOKE harnessos.llmtimeout=${LLM_TIMEOUT:-300}"

exec qemu-system-x86_64 \
    -M "$MACHINE" \
    -m "$MEM" \
    -smp "$SMP" \
    "${ACCEL_ARGS[@]}" \
    -kernel "$KERNEL" \
    "${NIC_ARGS[@]}" \
    "${DRIVES[@]}" \
    "${VGA_ARGS[@]}" \
    "${MONITOR_ARGS[@]}" \
    -append "$CMDLINE" \
    -nographic \
    -no-reboot \
    "$@"
