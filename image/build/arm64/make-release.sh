#!/usr/bin/env bash
# Assemble the ARM64 beta release bundle.
#
# Bundle: installer ISO, preinstalled disk, SBOM, docs, run.sh/verify.sh.
# Env: DIST_DIR, INCLUDE_USB=1, SIGNING_KEY=<ed25519 pem>.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"

if [ "${HARNESSOS_PRODUCTION:-0}" = "1" ]; then
    [ -n "${HARNESSOS_TRUST_DIR:-}" ] || die "production release requires HARNESSOS_TRUST_DIR"
    "$REPO_ROOT/scripts/check-production-trust.sh" "$HARNESSOS_TRUST_DIR"
fi
VERSION="$(versions_get harnessos_version || echo unknown)"
NAME="harnessos-arm64-$VERSION"
DIST="${DIST_DIR:-$REPO_ROOT/dist}"
STAGE="$DIST/$NAME"
OUT="$REPO_ROOT/image/out-arm64"

[ -f "$OUT/installer-arm64.iso" ] || die "missing installer-arm64.iso (make arm64-installer-iso)"
[ -f "$OUT/harnessos.img" ] || die "missing harnessos.img (make arm64-stage2)"
[ -f "$OUT/models.img" ] || die "missing models.img (make arm64-stage2)"
[ -f "$OUT/sbom.json" ] || die "missing sbom.json (make arm64-sbom)"

rm -rf "$STAGE"
mkdir -p "$STAGE"
cp "$OUT/installer-arm64.iso" "$STAGE/"
cp "$OUT/harnessos.img" "$STAGE/harnessos-arm64.img"
cp "$OUT/models.img" "$STAGE/"
cp "$OUT/sbom.json" "$STAGE/"
[ "${INCLUDE_USB:-0}" = "1" ] && cp "$OUT/installer-arm64.img" "$STAGE/"
cp "$REPO_ROOT/README.md" "$REPO_ROOT/LICENSE" "$STAGE/"
# Optional docs: the public snapshot keeps docs/ out of the repository.
[ -f "$REPO_ROOT/docs/OPS-ARM64.md" ] && cp "$REPO_ROOT/docs/OPS-ARM64.md" "$STAGE/INSTALL.md"
[ -f "$REPO_ROOT/docs/BETA-ARM64.md" ] && cp "$REPO_ROOT/docs/BETA-ARM64.md" "$STAGE/BETA.md"
printf '%s\n' "$VERSION" > "$STAGE/VERSION"

cat > "$STAGE/run.sh" <<'RUN'
#!/usr/bin/env bash
# Boot HarnessOS ARM64 from this bundle (HVF/KVM/TCG + AAVMF).
#
#   MODE=iso  ./run.sh        # installer ISO -> harnessos-target.img
#   MODE=disk ./run.sh        # preinstalled disk (default disk image)
#   SMOKE=1 MODE=disk ./run.sh
#   UI_PORT=8091 SSH_PORT=2224 ./run.sh
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MODE="${MODE:-iso}"
ISO="$DIR/installer-arm64.iso"
DISK="${DISK:-$DIR/harnessos-arm64.img}"
TARGET="${TARGET:-$DIR/harnessos-target.img}"

find_fw() {
    for candidate in "$@"; do
        [ -f "$candidate" ] && { printf '%s' "$candidate"; return 0; }
    done
    return 1
}
CODE="${AAVMF_CODE:-$(find_fw \
    /opt/homebrew/share/qemu/edk2-aarch64-code.fd \
    /usr/local/share/qemu/edk2-aarch64-code.fd \
    /usr/share/AAVMF/AAVMF_CODE.fd \
    /usr/share/qemu-efi-aarch64/QEMU_EFI.fd || true)}"
VARS_SRC="${AAVMF_VARS_SRC:-$(find_fw \
    /opt/homebrew/share/qemu/edk2-arm-vars.fd \
    /usr/local/share/qemu/edk2-arm-vars.fd \
    /usr/share/AAVMF/AAVMF_VARS.fd || true)}"
[ -n "$CODE" ] && [ -f "$CODE" ] || { echo "run.sh: AAVMF code not found; set AAVMF_CODE" >&2; exit 1; }
[ -n "$VARS_SRC" ] && [ -f "$VARS_SRC" ] || { echo "run.sh: AAVMF vars not found; set AAVMF_VARS_SRC" >&2; exit 1; }
VARS="$DIR/.AAVMF_VARS.fd"
[ -f "$VARS" ] || cp "$VARS_SRC" "$VARS"

ACCEL="${ACCEL:-auto}"
if [ "$ACCEL" = "auto" ]; then
    case "$(uname -s)" in
        Darwin) ACCEL=hvf ;;
        *) [ -w /dev/kvm ] && ACCEL=kvm || ACCEL=tcg ;;
    esac
fi
case "$ACCEL" in
    hvf) ACCEL_ARGS=(-accel hvf -cpu host) ;;
    kvm) ACCEL_ARGS=(-accel kvm -cpu host) ;;
    *) ACCEL_ARGS=(-accel tcg -cpu cortex-a72) ;;
esac

SSH_PORT="${SSH_PORT:-2223}"
UI_PORT="${UI_PORT:-8090}"
MODE_ARGS=()
if [ "$MODE" = "iso" ]; then
    [ -f "$ISO" ] || { echo "run.sh: $ISO missing" >&2; exit 1; }
    [ -f "$TARGET" ] || truncate -s 8G "$TARGET"
    MODE_ARGS=(
        -drive "file=$ISO,media=cdrom,if=none,id=cd0"
        -device virtio-scsi-pci -device scsi-cd,drive=cd0
        -drive "file=$TARGET,if=virtio,format=raw"
        -boot order=d
    )
else
    [ -f "$DISK" ] || { echo "run.sh: $DISK missing" >&2; exit 1; }
    if [ "${SMOKE:-0}" = "1" ]; then
        if command -v mcopy >/dev/null 2>&1; then
            TMP="$(mktemp -d)"
            dd if="$DISK" of="$TMP/esp.img" bs=1M skip=1 count=64 status=none
            printf '1\n' > "$TMP/smoke"
            mcopy -o -i "$TMP/esp.img" "$TMP/smoke" ::/SMOKE
            dd if="$TMP/esp.img" of="$DISK" bs=1M seek=1 conv=notrunc status=none
            rm -rf "$TMP"
        else
            echo "run.sh: mtools not found; assuming /SMOKE is already present" >&2
        fi
    fi
    MODELS="$DIR/models.img"
    [ -f "$MODELS" ] || { echo "run.sh: $MODELS missing" >&2; exit 1; }
    MODE_ARGS=(
        -drive "file=$DISK,if=virtio,format=raw,cache=writethrough"
        -drive "file=$MODELS,if=virtio,format=raw"
        -boot order=c
    )
fi

exec qemu-system-aarch64 -M virt -m "${MEM:-4G}" -smp "${SMP:-2}" \
    "${ACCEL_ARGS[@]}" \
    -drive "if=pflash,format=raw,readonly=on,file=$CODE" \
    -drive "if=pflash,format=raw,file=$VARS" \
    -netdev "user,id=net0,hostfwd=tcp:127.0.0.1:${SSH_PORT}-:22,hostfwd=tcp:127.0.0.1:${UI_PORT}-:8090" \
    -device virtio-net-pci,netdev=net0,romfile= \
    "${MODE_ARGS[@]}" -nographic -no-reboot "$@"
RUN
chmod 0755 "$STAGE/run.sh"

cat > "$STAGE/verify.sh" <<'VERIFY'
#!/usr/bin/env bash
# Verify the ARM64 beta bundle: required files, checksums, ISO/GPT magic.
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$DIR"
for file in installer-arm64.iso harnessos-arm64.img models.img sbom.json run.sh VERSION; do
    [ -f "$file" ] || { echo "verify: missing $file" >&2; exit 1; }
done
grep -q "beta" VERSION || { echo "verify: VERSION is not a beta build" >&2; exit 1; }
[ "$(dd if=installer-arm64.iso bs=1 skip=32769 count=5 2>/dev/null)" = "CD001" ] \
    || { echo "verify: installer-arm64.iso has no ISO9660 signature" >&2; exit 1; }
[ "$(dd if=harnessos-arm64.img bs=1 skip=512 count=8 2>/dev/null)" = "EFI PART" ] \
    || { echo "verify: harnessos-arm64.img has no GPT header" >&2; exit 1; }
if command -v sha256sum >/dev/null 2>&1; then
    sha256sum -c SHA256SUMS
elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 -c SHA256SUMS
else
    echo "verify: sha256sum or shasum required" >&2
    exit 1
fi
echo "verified: $(cat VERSION) (beta)"
VERIFY
chmod 0755 "$STAGE/verify.sh"

(
    cd "$STAGE"
    files="installer-arm64.iso harnessos-arm64.img models.img sbom.json run.sh verify.sh VERSION README.md LICENSE"
    for extra in INSTALL.md BETA.md installer-arm64.img; do
        [ -f "$extra" ] && files="$files $extra"
    done
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum $files > SHA256SUMS
    else
        shasum -a 256 $files > SHA256SUMS
    fi
)

TARBALL="$DIST/$NAME.tar.gz"
rm -f "$TARBALL" "$TARBALL.sha256" "$TARBALL.sig"
python3 "$REPO_ROOT/scripts/make-release-tar.py" "$DIST" "$NAME" "$TARBALL"
if command -v sha256sum >/dev/null 2>&1; then
    (cd "$DIST" && sha256sum "$NAME.tar.gz" | awk '{print $1}' > "$NAME.tar.gz.sha256")
else
    (cd "$DIST" && shasum -a 256 "$NAME.tar.gz" | awk '{print $1}' > "$NAME.tar.gz.sha256")
fi

if [ -n "${SIGNING_KEY:-}" ] && [ -f "$SIGNING_KEY" ]; then
    openssl pkeyutl -sign -rawin -inkey "$SIGNING_KEY" -in "$TARBALL" -out "$TARBALL.sig"
    log "signed: $TARBALL.sig"
fi

log "release: $TARBALL ($(du -h "$TARBALL" | cut -f1))"
log "sha256: $(cat "$TARBALL.sha256")"
