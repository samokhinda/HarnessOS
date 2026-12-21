#!/usr/bin/env bash
# ARM64 UEFI smoke: boot the GPT disk with /SMOKE, expect pid1 mounts, harnessd
# ready, LLM self-test and a clean poweroff.
#
# Runs QEMU on the host (HVF/KVM); mtools work happens in the arm64 container.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"

OUT="$REPO_ROOT/image/out-arm64"
DISK="$OUT/harnessos.img"
LOG="$OUT/smoke.log"
TIMEOUT="${SMOKE_TIMEOUT:-600}"
# Guest LLM readiness budget. GRUB defaults to 300s, which is not enough for
# llama-server warmup under TCG; keep it inside the wall-clock TIMEOUT.
LLM_BUDGET="${LLM_TIMEOUT:-$(( TIMEOUT > 120 ? TIMEOUT - 60 : TIMEOUT ))}"
RUN="$OUT/run"
mkdir -p "$RUN"
DISK="$RUN/smoke-disk.img"
MODEL_COPY="$RUN/smoke-model.img"
[ -f "$OUT/harnessos.img" ] || die "missing $OUT/harnessos.img (run make arm64-disk)"
[ -f "$OUT/models.img" ] || die "missing $OUT/models.img (run make model)"
# Run on copies: an interactive `make console` may hold write locks on the
# canonical disk/model and occupy the UI port.
cp -c "$OUT/harnessos.img" "$DISK" 2>/dev/null || cp "$OUT/harnessos.img" "$DISK"
cp -c "$OUT/models.img" "$MODEL_COPY" 2>/dev/null || cp "$OUT/models.img" "$MODEL_COPY"
export HARNESSOS_DISK="$DISK" MODEL_IMG="$MODEL_COPY"
export SSH_PORT="${SMOKE_SSH_PORT:-2224}"
export UI_PORT="${SMOKE_UI_PORT:-8099}"
export AAVMF_VARS="$RUN/smoke-vars.fd"
rm -f "$AAVMF_VARS"


need_cmd docker

marker() {
    local action="$1"
    shift
    local rel="${DISK#"$REPO_ROOT"/}"
    docker run --rm --platform linux/arm64 -v "$REPO_ROOT:/work" -w /work \
        harnessos-build-arm64 ./image/build/arm64/esp-edit.sh "/work/$rel" "$action" "$@"
}

cleanup() { marker smoke-clear >/dev/null 2>&1 || true; }
trap cleanup EXIT

# Fresh AAVMF NVRAM: the HarnessBoot attempt counter must start at zero.
rm -f "$OUT/AAVMF_VARS.fd"
marker smoke-set "$LLM_BUDGET"
log "ARM64 smoke: boot (timeout ${TIMEOUT}s, llm budget ${LLM_BUDGET}s)"
set +e
timeout "$TIMEOUT" "$REPO_ROOT/image/build/arm64/run-qemu-uefi.sh" >"$LOG" 2>&1
status=$?
set -e

if [ "${REQUIRE_LUKS:-0}" = "1" ] && ! grep -q 'state layer: .*unlocked (LUKS)' "$LOG"; then
    tail -n 60 "$LOG" >&2
    die "ARM64 LUKS smoke: state was not unlocked"
fi
if grep -q 'HARNESSOS_PID1: .*model=ok state=ok esp=ok' "$LOG" \
    && grep -q 'HARNESSOS_SMOKE: harnessd=ready llm=ready' "$LOG" \
    && grep -q 'HARNESSOS_READY' "$LOG"; then
    log "ARM64 PASS: pid1 mounts, ESP/model/state, harnessd ready, LLM ok, clean poweroff"
    exit 0
fi
tail -n 60 "$LOG" >&2
die "ARM64 smoke FAIL (qemu status $status); log: $LOG"
