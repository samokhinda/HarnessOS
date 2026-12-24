#!/usr/bin/env bash
# Phase 1 installer test: harness-install writes a target disk, the installed
# disk boots in UEFI QEMU (single disk: model on p5) and passes smoke.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"
INSTALL="target/release/harness-install"
[ -x "$INSTALL" ] || { echo "install: build harness-install first (cargo build --release -p harnessos-installer)"; exit 1; }
TARGET="$(mktemp -u /tmp/harness-target-XXXX.img)"
LOG="$(mktemp)"
VARS="$(mktemp)"
cleanup() { rm -f "$TARGET" "$LOG" "$VARS"; }
trap cleanup EXIT

SMALL="$(mktemp -u /tmp/harness-small-XXXX.img)"
truncate -s 256M "$SMALL"
if "$INSTALL" --target "$SMALL" --yes --force >/dev/null 2>&1; then
    echo "install: FAIL: installer accepted a too-small target" >&2
    rm -f "$SMALL"
    exit 1
fi
rm -f "$SMALL"
echo "install: too-small target rejected"

truncate -s 4G "$TARGET"
echo "install: target $TARGET"
"$INSTALL" --target "$TARGET" --artifacts image/out --dry-run --work-mb 256     >"$LOG" 2>&1
grep -q "work=256MiB" "$LOG" || { echo "install: dry-run plan missing work size" >&2; exit 1; }
if sgdisk -p "$TARGET" | grep -q "HarnessOS A"; then
    echo "install: dry-run modified the target" >&2
    exit 1
fi
"$INSTALL" --target "$TARGET" --artifacts image/out --yes --force --smoke
sgdisk -p "$TARGET" | grep -q "HarnessOS work" || {
    echo "install: work partition missing" >&2; exit 1; }

OVMF_CODE="/usr/share/OVMF/OVMF_CODE_4M.fd"
OVMF_VARS="/usr/share/OVMF/OVMF_VARS_4M.fd"
[ -f "$OVMF_CODE" ] || { echo "install: OVMF missing"; exit 1; }
cp "$OVMF_VARS" "$VARS"
set +e
timeout 500 qemu-system-x86_64 -M pc -m 2G -smp 2 -accel tcg -cpu qemu64 \
    -drive if=pflash,format=raw,readonly=on,file="$OVMF_CODE" \
    -drive if=pflash,format=raw,file="$VARS" \
    -drive "file=$TARGET,if=virtio,format=raw,cache=writethrough" \
    -nographic -no-reboot >"$LOG" 2>&1
status=$?
set -e
if grep -q "HARNESSOS_PID1: .*model=ok state=ok" "$LOG" \
    && grep -q "boot commit: boot_success=1" "$LOG" \
    && grep -q "HARNESSOS_SMOKE: harnessd=ready llm=ready" "$LOG" \
    && [ "$status" -eq 0 ]; then
    echo "install: PASS (installed disk booted, model p5 mounted, smoke ok)"
    exit 0
fi
tail -n 60 "$LOG" >&2
echo "install: FAIL (qemu $status)" >&2
exit 1
