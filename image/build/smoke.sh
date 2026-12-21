#!/usr/bin/env bash
# QEMU smoke test: boot, assert HARNESSOS_READY, assert clean smoke poweroff.
#
# Env: SMOKE_TIMEOUT (default 120s), FORCE=1 to rebuild artifacts.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

require_linux

LOG="$OUT_DIR/smoke.log"
TIMEOUT="${SMOKE_TIMEOUT:-600}"

SLOT="${SLOT:-}"
IMG="$OUT_DIR/harnessos-a.img"
if [ -n "$SLOT" ] && [ -f "$OUT_DIR/harnessos-$SLOT.img" ]; then
    IMG="$OUT_DIR/harnessos-$SLOT.img"
fi

# UEFI/GPT boot is used when the disk image is GPT and OVMF is installed;
# UEFI=0 forces the legacy direct-kernel path (used by legacy A/B tests).
UEFI_DISK=0
OVMF_FOUND=""
for candidate in /usr/share/OVMF/OVMF_CODE_4M.fd /usr/share/OVMF/OVMF_CODE.fd; do
    [ -f "$candidate" ] && { OVMF_FOUND="$candidate"; break; }
done
if [ "${UEFI:-auto}" = "0" ]; then
    OVMF_FOUND=""
fi
if [ -f "$OUT_DIR/harnessos.img" ] && [ -n "$OVMF_FOUND" ] \
    && command -v sgdisk >/dev/null 2>&1 \
    && sgdisk -p "$OUT_DIR/harnessos.img" >/dev/null 2>&1; then
    UEFI_DISK=1
fi

if [ "$UEFI_DISK" = "1" ]; then
    log "UEFI boot: GPT disk (slot selection is the GRUB default)"
    [ -f "$OUT_DIR/bzImage" ] || "$REPO_ROOT/image/build/build-kernel.sh"
    [ -d "$OUT_DIR/rootfs-a" ] && [ -d "$OUT_DIR/rootfs-b" ] \
        || "$REPO_ROOT/image/build/build-slots.sh"
    [ -f "$OUT_DIR/harnessos.img" ] || "$REPO_ROOT/image/build/build-disk.sh"
    [ -f "$OUT_DIR/models.img" ] || "$REPO_ROOT/image/build/build-model.sh"
else
    # Legacy direct-kernel path (pre-B1 artifacts).
    [ -f "$OUT_DIR/bzImage" ] || "$REPO_ROOT/image/build/build-kernel.sh"
    [ -x "$OUT_DIR/llama/llama-server" ] || "$REPO_ROOT/image/build/build-llama.sh"
    [ -d "$OUT_DIR/rootfs" ] || "$REPO_ROOT/image/build/build-rootfs.sh"
    [ -f "$IMG" ] || "$REPO_ROOT/image/build/mkimage.sh"
    [ -f "$OUT_DIR/models.img" ] || "$REPO_ROOT/image/build/build-model.sh"
fi

ATTEMPTS="${SMOKE_RETRIES:-2}"
attempt=1
while [ "$attempt" -le "$ATTEMPTS" ]; do
    log "boot attempt $attempt/$ATTEMPTS (timeout ${TIMEOUT}s)"
    set +e
    SMOKE=1 timeout "$TIMEOUT" "$REPO_ROOT/image/build/run-qemu.sh" >"$LOG" 2>&1
    status=$?
    set -e

    if grep -q 'HARNESSOS_READY' "$LOG" \
        && grep -q 'HARNESSOS_PID1: mounts=ok net=ok cgroup2=ok model=ok state=ok' "$LOG" \
        && grep -q 'HARNESSOS_SMOKE: harnessd=ready llm=ready' "$LOG" \
        && [ "$status" -eq 0 ]; then
        log "PASS: pid1 booted, mounts/cgroup2 ok, harnessd ready, LLM self-test ok, clean poweroff"
        exit 0
    fi
    warn "attempt $attempt: smoke assertions failed (qemu status $status)"

    attempt=$((attempt + 1))
done

tail -n 40 "$LOG" >&2
die "FAIL after $ATTEMPTS attempt(s); full log: $LOG"
