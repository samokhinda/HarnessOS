#!/usr/bin/env bash
# Boot the ARM64 UEFI GPT disk under AAVMF + HVF (macOS) or KVM (Linux).
#
# Env: HARNESSOS_DISK, MODEL_IMG, AAVMF_CODE, AAVMF_VARS, MEM, SMP, SSH_PORT,
#      ACCEL=auto|hvf|kvm|tcg (tcg is for CI/debug; HVF/KVM for speed).
#      UI_PORT=8090 forwards the web UI (harnessui) to 127.0.0.1.
#      HOST_SHARE=/absolute/host/dir exports a 9p share (mount_tag=hostshare).
#      HOST_SHARE_TAG=hostshare overrides the mount tag; HOST_SHARE_RO=1 mounts ro.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"

OUT="$REPO_ROOT/image/out-arm64"
DISK="${HARNESSOS_DISK:-$OUT/harnessos.img}"
# Tests boot from their own model-layer copy: the interactive x86 console may
# still hold a write lock on image/out/models.img. APFS clone when available.
MODEL_SRC="$REPO_ROOT/image/out/models.img"
if [ -z "${MODEL_IMG:-}" ]; then
    MODEL_IMG="$OUT/models.img"
    if [ ! -f "$MODEL_IMG" ] || [ "$MODEL_SRC" -nt "$MODEL_IMG" ]; then
        rm -f "$MODEL_IMG"
        if [ "$(uname -s)" = "Darwin" ]; then
            cp -c "$MODEL_SRC" "$MODEL_IMG"
        else
            cp "$MODEL_SRC" "$MODEL_IMG"
        fi
    fi
fi
VARS="$OUT/AAVMF_VARS.fd"
MEM="${MEM:-4G}"
SMP="${SMP:-2}"
SSH_PORT="${SSH_PORT:-2223}"
UI_PORT="${UI_PORT:-8090}"

need_cmd qemu-system-aarch64
[ -f "$DISK" ] || die "missing $DISK (run make arm64-disk)"
[ -f "$MODEL_IMG" ] || die "missing $MODEL_IMG (run make model)"

MODE="${ACCEL:-auto}"
case "$(uname -s)" in
    Darwin)
        if [ "$MODE" = "tcg" ]; then
            ACCEL_ARGS=(-accel tcg -cpu "${TCG_CPU:-cortex-a72}")
        else
            [ "$(sysctl -n kern.hv_support 2>/dev/null || echo 0)" = "1" ] \
                || die "Hypervisor.framework is not available"
            ACCEL_ARGS=(-accel hvf -cpu host)
        fi
        CODE="${AAVMF_CODE:-/opt/homebrew/share/qemu/edk2-aarch64-code.fd}"
        VARS_SRC="${AAVMF_VARS_SRC:-/opt/homebrew/share/qemu/edk2-arm-vars.fd}"
        ;;
    Linux)
        if [ "$MODE" = "tcg" ]; then
            ACCEL_ARGS=(-accel tcg -cpu "${TCG_CPU:-cortex-a72}")
        else
            [ -w /dev/kvm ] || die "no /dev/kvm on this host"
            ACCEL_ARGS=(-enable-kvm -cpu host)
        fi
        CODE="${AAVMF_CODE:-/usr/share/AAVMF/AAVMF_CODE.fd}"
        VARS_SRC="${AAVMF_VARS_SRC:-/usr/share/AAVMF/AAVMF_VARS.fd}"
        ;;
    *) die "unsupported host: $(uname -s)" ;;
esac

[ -f "$CODE" ] || die "AAVMF code not found: $CODE"
if [ -n "${AAVMF_VARS:-}" ]; then
    VARS="$AAVMF_VARS"
fi
if [ ! -f "$VARS" ]; then
    [ -f "$VARS_SRC" ] || die "AAVMF vars not found: $VARS_SRC"
    mkdir -p "$(dirname "$VARS")"
    cp "$VARS_SRC" "$VARS"
fi

FW_CFG_ARGS=()
if [ -f "$OUT/state.luks.key" ]; then
    FW_CFG_ARGS+=(-fw_cfg "name=opt/harnessos/state-key,file=$OUT/state.luks.key")
fi

VFS_ARGS=()
if [ -n "${HOST_SHARE:-}" ]; then
    [ -d "$HOST_SHARE" ] || die "HOST_SHARE is not a directory: $HOST_SHARE"
    share_tag="${HOST_SHARE_TAG:-hostshare}"
    share_spec="local,path=$HOST_SHARE,mount_tag=$share_tag,security_model=none,id=$share_tag"
    if [ "${HOST_SHARE_RO:-0}" = "1" ]; then
        share_spec="$share_spec,readonly=on"
    fi
    VFS_ARGS=(-virtfs "$share_spec")
fi

exec qemu-system-aarch64 \
    -M virt -m "$MEM" -smp "$SMP" \
    "${ACCEL_ARGS[@]}" \
    -drive if=pflash,format=raw,readonly=on,file="$CODE" \
    -drive if=pflash,format=raw,file="$VARS" \
    -netdev "user,id=net0,hostfwd=tcp:127.0.0.1:${SSH_PORT}-:22,hostfwd=tcp:127.0.0.1:${UI_PORT}-:8090" \
    -device virtio-net-pci,netdev=net0,romfile= \
    "${VFS_ARGS[@]}" \
    -drive "file=$DISK,if=virtio,format=raw,cache=writethrough" \
    -drive "file=$MODEL_IMG,if=virtio,format=raw" \
    "${FW_CFG_ARGS[@]}" \
    -nographic -no-reboot
