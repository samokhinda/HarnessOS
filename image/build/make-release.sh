#!/usr/bin/env bash
# Assemble the HarnessOS UEFI release bundle.
#
# Requires: image/out/harnessos.img (GPT disk), models.img and sbom.json.
# Output: dist/harnessos-<version>.tar.gz (+ .sha256)
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

require_linux
need_cmd tar
need_cmd python3
need_cmd sha256sum

if [ "${HARNESSOS_PRODUCTION:-0}" = "1" ]; then
    [ -n "${HARNESSOS_TRUST_DIR:-}" ] || die "production release requires HARNESSOS_TRUST_DIR"
    "$REPO_ROOT/scripts/check-production-trust.sh" "$HARNESSOS_TRUST_DIR"
fi
VERSION="$(versions_get harnessos_version || echo 1.1.0)"
NAME="harnessos-$VERSION"
DIST="${DIST_DIR:-$REPO_ROOT/dist}"
STAGE="$DIST/$NAME"
OUT="$OUT_DIR"

for artifact in harnessos.img models.img sbom.json; do
    [ -f "$OUT/$artifact" ] || die "missing $OUT/$artifact (run 'make slots' and 'make sbom' first)"
done
for file in README.md LICENSE; do
    [ -f "$REPO_ROOT/$file" ] || die "missing $REPO_ROOT/$file"
done

# Ensure the released disk boots normally (no leftover /SMOKE marker).
if command -v mdel >/dev/null 2>&1; then
    TMP_ESP="$(mktemp)"
    dd if="$OUT/harnessos.img" of="$TMP_ESP" bs=1M skip=1 count=64 status=none
    mdel -i "$TMP_ESP" ::/SMOKE 2>/dev/null || true
    dd if="$TMP_ESP" of="$OUT/harnessos.img" bs=1M seek=1 conv=notrunc status=none
    rm -f "$TMP_ESP"
fi
rm -rf "$STAGE"
mkdir -p "$STAGE"
cp "$OUT/harnessos.img" "$OUT/models.img" "$OUT/sbom.json" "$STAGE/"
cp "$REPO_ROOT/README.md" "$REPO_ROOT/LICENSE" "$STAGE/"
# Optional docs: the public snapshot keeps docs/ out of the repository.
[ -f "$REPO_ROOT/docs/OPS-TESTING.md" ] && cp "$REPO_ROOT/docs/OPS-TESTING.md" "$STAGE/TESTING.md"
[ -f "$REPO_ROOT/docs/OPS-INSTALL.md" ] && cp "$REPO_ROOT/docs/OPS-INSTALL.md" "$STAGE/INSTALL.md"
[ -x "$REPO_ROOT/target/release/harness-install" ] || die "missing harness-install (make installer)"
cp "$REPO_ROOT/target/release/harness-install" "$STAGE/harness-install"
printf '%s\n' "$VERSION" > "$STAGE/VERSION"

cat > "$STAGE/run.sh" <<'RUN'
#!/usr/bin/env bash
# Boot HarnessOS v1.1 from this bundle (UEFI + OVMF).
#
#   ./run.sh                 # boot the slot selected in grubenv (A by default)
#   SSH: after boot, run `harnessctl remote add-key "<pubkey>"` in the serial
#   console, then `ssh -p 2222 -i key root@127.0.0.1`.
#   SMOKE=1 ./run.sh         # boot, run health checks, power off
#   MEM=4G SMP=4 ./run.sh
#   ./slot.sh b              # switch to slot B before boot (requires mtools/grub-editenv)
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DISK="$DIR/harnessos.img"
MODELS="$DIR/models.img"
[ -f "$DISK" ] || { echo "run.sh: harnessos.img missing" >&2; exit 1; }

OVMF_CODE="${OVMF_CODE:-}"
OVMF_VARS="${OVMF_VARS:-}"
if [ -z "$OVMF_CODE" ]; then
    for candidate in /usr/share/OVMF/OVMF_CODE_4M.fd /usr/share/OVMF/OVMF_CODE.fd \
        /usr/share/edk2/x64/OVMF_CODE.fd /usr/share/edk2/ovmf/OVMF_CODE.fd; do
        [ -f "$candidate" ] && { OVMF_CODE="$candidate"; break; }
    done
fi
if [ -z "$OVMF_VARS" ]; then
    for candidate in /usr/share/OVMF/OVMF_VARS_4M.fd /usr/share/OVMF/OVMF_VARS.fd \
        /usr/share/edk2/x64/OVMF_VARS.fd /usr/share/edk2/ovmf/OVMF_VARS.fd; do
        [ -f "$candidate" ] && { OVMF_VARS="$candidate"; break; }
    done
fi
[ -n "$OVMF_CODE" ] && [ -f "$OVMF_CODE" ] || { echo "run.sh: install OVMF (ovmf package) or set OVMF_CODE" >&2; exit 1; }
[ -n "$OVMF_VARS" ] && [ -f "$OVMF_VARS" ] || { echo "run.sh: OVMF vars not found; set OVMF_VARS" >&2; exit 1; }

VARS="$DIR/.OVMF_VARS.fd"
[ -f "$VARS" ] || cp "$OVMF_VARS" "$VARS"

if [ "${SMOKE:-0}" = "1" ]; then
    command -v mcopy >/dev/null 2>&1 || { echo "run.sh: SMOKE=1 needs mtools (mcopy/mdel)" >&2; exit 1; }
    TMP="$(mktemp -d)"
    trap 'rm -rf "$TMP"' EXIT
    dd if="$DISK" of="$TMP/esp.img" bs=1M skip=1 count=64 status=none
    if command -v mdel >/dev/null 2>&1; then mdel -i "$TMP/esp.img" ::/SMOKE 2>/dev/null || true; fi
    printf '1\n' > "$TMP/smoke"
    mcopy -o -i "$TMP/esp.img" "$TMP/smoke" ::/SMOKE
    dd if="$TMP/esp.img" of="$DISK" bs=1M seek=1 conv=notrunc status=none
fi

SSH_PORT="${SSH_PORT:-2222}"
NIC_ARGS=(-netdev "user,id=net0,hostfwd=tcp:127.0.0.1:${SSH_PORT}-:22" -device e1000e,netdev=net0)
FW_CFG_ARGS=()
if [ -n "${LLM_KEY_FILE:-}" ]; then
    FW_CFG_ARGS=(-fw_cfg "name=opt/harnessos/llm-key-${LLM_KEY_PROFILE:-cloud-openai},file=$LLM_KEY_FILE")
fi
DRIVES=(-drive "file=$DISK,if=virtio,format=raw,cache=writethrough")
[ -f "$MODELS" ] && DRIVES+=(-drive "file=$MODELS,if=virtio,format=raw")
ACCEL_ARGS=()
if [ "${ACCEL:-auto}" = "kvm" ] || { [ "${ACCEL:-auto}" = "auto" ] && [ -w /dev/kvm ]; }; then
    ACCEL_ARGS=(-enable-kvm -cpu host)
else
    ACCEL_ARGS=(-accel tcg -cpu qemu64)
fi

exec qemu-system-x86_64 -M pc -m "${MEM:-2G}" -smp "${SMP:-2}" \
    "${ACCEL_ARGS[@]}" \
    -drive "if=pflash,format=raw,readonly=on,file=$OVMF_CODE" \
    -drive "if=pflash,format=raw,file=$VARS" \
    "${NIC_ARGS[@]}" \
    "${FW_CFG_ARGS[@]}" \
    "${DRIVES[@]}" -nographic -no-reboot "$@"
RUN
chmod 0755 "$STAGE/run.sh"

cat > "$STAGE/slot.sh" <<'SLOT'
#!/usr/bin/env bash
# Switch the boot slot inside the release disk (grubenv on the ESP).
#   ./slot.sh status | ./slot.sh a | ./slot.sh b
# Requires dd, mcopy and grub-editenv (mtools/grub-common).
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DISK="$DIR/harnessos.img"
[ -f "$DISK" ] || { echo "slot.sh: harnessos.img missing" >&2; exit 1; }
for tool in dd mcopy grub-editenv; do
    command -v "$tool" >/dev/null 2>&1 || { echo "slot.sh: $tool is required" >&2; exit 1; }
done
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
dd if="$DISK" of="$TMP/esp.img" bs=1M skip=1 count=64 status=none
mcopy -i "$TMP/esp.img" ::/EFI/BOOT/grubenv "$TMP/grubenv"
case "${1:-status}" in
    status) grub-editenv "$TMP/grubenv" list ;;
    a|b)
        value=0; [ "$1" = "b" ] && value=1
        grub-editenv "$TMP/grubenv" set default="$value" boot_success=0 boot_attempts=0
        grub-editenv "$TMP/grubenv" list
        mcopy -o -i "$TMP/esp.img" "$TMP/grubenv" ::/EFI/BOOT/grubenv
        dd if="$TMP/esp.img" of="$DISK" bs=1M seek=1 conv=notrunc status=none
        echo "slot.sh: next boot uses slot $1"
        ;;
    *) echo "usage: slot.sh status|a|b" >&2; exit 2 ;;
esac
SLOT
chmod 0755 "$STAGE/slot.sh"

cat > "$STAGE/verify.sh" <<'VERIFY'
#!/usr/bin/env bash
# Verify the release bundle: required files + SHA256SUMS.
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$DIR"
for file in harnessos.img models.img sbom.json harness-install; do
    [ -f "$file" ] || { echo "verify: missing $file" >&2; exit 1; }
done
if command -v sgdisk >/dev/null 2>&1; then
    sgdisk -p harnessos.img >/dev/null || { echo "verify: harnessos.img is not a GPT disk" >&2; exit 1; }
fi
if command -v sha256sum >/dev/null 2>&1; then
    sha256sum -c SHA256SUMS
elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 -c SHA256SUMS
else
    echo "verify: sha256sum or shasum is required" >&2
    exit 1
fi
echo "release verified: $(cat VERSION 2>/dev/null || echo unknown)"
VERIFY
chmod 0755 "$STAGE/verify.sh"

(
    cd "$STAGE"
    files="harnessos.img models.img sbom.json harness-install run.sh slot.sh verify.sh VERSION README.md LICENSE"
    for extra in INSTALL.md TESTING.md; do
        [ -f "$extra" ] && files="$files $extra"
    done
    sha256sum $files > SHA256SUMS
)

TARBALL="$DIST/$NAME.tar.gz"
rm -f "$TARBALL" "$TARBALL.sha256" "$TARBALL.sig"
python3 "$REPO_ROOT/scripts/make-release-tar.py" "$DIST" "$NAME" "$TARBALL"
(cd "$DIST" && sha256sum "$NAME.tar.gz" | awk '{print $1}' > "$NAME.tar.gz.sha256")
if [ -n "${SIGNING_KEY:-}" ] && [ -f "$SIGNING_KEY" ]; then
    need_cmd openssl
    openssl pkeyutl -sign -rawin -inkey "$SIGNING_KEY" -in "$TARBALL" -out "$TARBALL.sig"
    log "signed: $TARBALL.sig"
fi

log "release: $TARBALL ($(du -h "$TARBALL" | cut -f1))"
log "sha256: $(cat "$TARBALL.sha256")"
