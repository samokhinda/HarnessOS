#!/usr/bin/env bash
# Edit files on the ESP of the ARM64 GPT disk. Runs inside the arm64 build
# container (needs mtools); the host has no FAT tooling by default.
#
# Usage: esp-edit.sh <disk> smoke-set [llm-timeout]|smoke-clear
#                          ota-request <0|1>|ota-clear
#                          boot-grub   (debug: boot grub-a directly, no HarnessBoot)
set -euo pipefail

DISK="$1"
ACTION="$2"
[ -f "$DISK" ] || { echo "esp-edit: missing $DISK" >&2; exit 1; }
need_cmd() { command -v "$1" >/dev/null 2>&1 || { echo "esp-edit: missing $1" >&2; exit 1; }; }
need_cmd dd
need_cmd mcopy
need_cmd mdel

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
ESP="$TMP/esp.img"
dd if="$DISK" of="$ESP" bs=1M skip=1 count=64 status=none

put() {
    printf '%s' "$2" > "$TMP/file"
    mcopy -o -i "$ESP" "$TMP/file" "::$1"
}

case "$ACTION" in
    smoke-set)
        put /SMOKE "1"
        # Optional LLM readiness budget in seconds (pid1 clamps to 10..3600).
        # CI on TCG needs more than the 300s GRUB default. GRUB `source`s it.
        if [ -n "${3:-}" ]; then put /SMOKE_LLM_TIMEOUT "set llmtimeout=$3"; fi
        ;;
    smoke-clear)
        mdel -i "$ESP" ::/SMOKE 2>/dev/null || true
        mdel -i "$ESP" ::/SMOKE_LLM_TIMEOUT 2>/dev/null || true
        ;;
    ota-request)
        value="${3:?ota-request needs 0 or 1}"
        put /EFI/BOOT/ota-request "$value"
        ;;
    ota-clear) mdel -i "$ESP" ::/EFI/BOOT/ota-request 2>/dev/null || true ;;
    boot-grub)
        # Debug: boot GRUB directly instead of HarnessBoot (no A/B manager).
        src="/work/image/out-arm64/disk-stage/grub-a.efi"
        [ -f "$src" ] || { echo "esp-edit: missing $src" >&2; exit 1; }
        mcopy -o -i "$ESP" "$src" ::/EFI/BOOT/BOOTAA64.EFI
        ;;
    *) echo "esp-edit: unknown action $ACTION" >&2; exit 2 ;;
esac

dd if="$ESP" of="$DISK" bs=1M seek=1 conv=notrunc status=none
