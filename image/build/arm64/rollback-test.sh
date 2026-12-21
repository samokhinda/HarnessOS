#!/usr/bin/env bash
# ARM64 A/B rollback gate.
#
# Precondition: image/out-arm64/harnessos.img was built with BROKEN_SLOT_B=1.
# Flow:
#   1. write an OTA request for slot B (the broken slot) to the ESP;
#   2. boot twice: HarnessBoot counts the failed attempts on slot B;
#   3. third boot: HarnessBoot sees attempts >= 2, flips to slot A;
#   4. boot slot A with /SMOKE and expect a clean ready.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"

OUT="$REPO_ROOT/image/out-arm64"
DISK="$OUT/harnessos.img"
VARS="$OUT/AAVMF_VARS.fd"
TIMEOUT="${BOOT_TIMEOUT:-40}"
SMOKE_TIMEOUT="${SMOKE_TIMEOUT:-600}"

[ -f "$DISK" ] || die "missing $DISK (build with BROKEN_SLOT_B=1)"
need_cmd docker
need_cmd timeout

export SSH_PORT="${SSH_PORT:-2224}"
export UI_PORT="${UI_PORT:-8099}"
id="$(date +%s)-$$"
log_prefix="$OUT/rollback-$id"
marker() {
    local action="$1"
    shift || true
    docker run --rm --platform linux/arm64 -v "$REPO_ROOT:/work" -w /work \
        harnessos-build-arm64 ./image/build/arm64/esp-edit.sh \
        /work/image/out-arm64/harnessos.img "$action" "$@"
}
cleanup() { marker smoke-clear >/dev/null 2>&1 || true; }
trap cleanup EXIT

# Fresh NVRAM so the HarnessBoot counters start at zero.
rm -f "$VARS"
marker ota-request 1

for boot in 1 2 3; do
    log "rollback boot $boot (slot B expected on 1-2, flip on 3)"
    set +e
    timeout "$TIMEOUT" "$REPO_ROOT/image/build/arm64/run-qemu-uefi.sh" >"$log_prefix-$boot.log" 2>&1
    set -e
done

grep -q 'slot=B attempts=1' "$log_prefix-1.log" || { tail -20 "$log_prefix-1.log" >&2; die "boot 1: expected slot B attempt 1"; }
grep -q 'slot=B attempts=2' "$log_prefix-2.log" || { tail -20 "$log_prefix-2.log" >&2; die "boot 2: expected slot B attempt 2"; }
if ! grep -q 'attempts exhausted: flipping slot' "$log_prefix-3.log"; then
    tail -30 "$log_prefix-3.log" >&2
    die "boot 3: expected HarnessBoot to flip the slot"
fi
grep -q 'slot=A attempts=1' "$log_prefix-3.log" || { tail -30 "$log_prefix-3.log" >&2; die "boot 3: expected slot A after flip"; }

log "rollback: HarnessBoot flipped B -> A after failed attempts"
marker smoke-set
set +e
timeout "$SMOKE_TIMEOUT" "$REPO_ROOT/image/build/arm64/run-qemu-uefi.sh" >"$log_prefix-4.log" 2>&1
set -e
grep -q 'HARNESSOS_READY' "$log_prefix-4.log" || { tail -40 "$log_prefix-4.log" >&2; die "slot A did not become ready after rollback"; }
log "ARM64 rollback PASS: slot A boots after B failures; logs: $log_prefix-*.log"
