#!/usr/bin/env bash
# ARM64 beta release gate: bundle verify + SMOKE boot of the bundled disk.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../../image/build/lib.sh"

VERSION="$(versions_get harnessos_version || echo unknown)"
DIST="${DIST_DIR:-$REPO_ROOT/dist}"
TARBALL="$DIST/harnessos-arm64-$VERSION.tar.gz"
"$REPO_ROOT/tests/release/reproducible.sh"
WORK="$REPO_ROOT/image/out-arm64/release-test"

[ -f "$TARBALL" ] || die "missing $TARBALL (run make arm64-release)"
[ -x "$REPO_ROOT/tests/release/trust_separation.sh" ] && "$REPO_ROOT/tests/release/trust_separation.sh"
if [ -n "${RELEASE_PUBKEY:-}" ]; then
    [ -f "$TARBALL.sig" ] || die "missing $TARBALL.sig (set SIGNING_KEY for make arm64-release)"
    "$REPO_ROOT/scripts/verify-release-signature.sh" "$TARBALL" "$RELEASE_PUBKEY"
    TAMPER_DIR="$(mktemp -d)"
    cp "$TARBALL" "$TAMPER_DIR/tampered.tar.gz"
    printf 'tamper' >> "$TAMPER_DIR/tampered.tar.gz"
    cp "$TARBALL.sig" "$TAMPER_DIR/tampered.tar.gz.sig"
    if "$REPO_ROOT/scripts/verify-release-signature.sh" "$TAMPER_DIR/tampered.tar.gz" "$RELEASE_PUBKEY" >/dev/null 2>&1; then
        rm -rf "$TAMPER_DIR"; die "tampered release tarball passed signature verification"
    fi
    rm -rf "$TAMPER_DIR"
    log "release: signature verified (and tamper rejected)"
fi
rm -rf "$WORK"; mkdir -p "$WORK"
tar -C "$WORK" -xzf "$TARBALL"
BUNDLE="$WORK/harnessos-arm64-$VERSION"
[ -d "$BUNDLE" ] || die "bundle root not found in $TARBALL"

log "release: verify bundle"
( cd "$BUNDLE" && ./verify.sh )

python3 - "$BUNDLE" <<'PY'
import hashlib, json, os, sys
bundle = sys.argv[1]
sbom = json.load(open(os.path.join(bundle, "sbom.json")))
assert sbom.get("schema") == "harnessos-sbom/1", sbom.get("schema")
trust_entries = [p for p in sbom["packages"] if p.get("type") == "trust"]
trust = {p["name"].rsplit("/", 1)[-1] for p in trust_entries}
assert {"agent.pub", "tool.pub", "runtime.pub"} <= trust, trust
for package in sbom["packages"]:
    path = os.path.join(bundle, package["name"])
    if not os.path.isfile(path):
        continue
    digest = hashlib.sha256(open(path, "rb").read()).hexdigest()
    assert digest == package["sha256"], package["name"]
if os.environ.get("PROD_TRUST_DIR"):
    trust_dir = os.environ["PROD_TRUST_DIR"]
    expected = {}
    for name in ("agent.pub", "tool.pub", "runtime.pub"):
        path = os.path.join(trust_dir, name)
        expected[name] = hashlib.sha256(open(path, "rb").read()).hexdigest()
    actual = {p["name"].rsplit("/", 1)[-1]: p["sha256"] for p in trust_entries}
    for name, digest in expected.items():
        assert actual.get(name) == digest, f"SBOM trust hash mismatch for {name}"
    print("release: SBOM trust roots match production trust dir")
print("release: SBOM matches bundled artifacts and lists trust roots")
PY

log "release: inject /SMOKE into the bundled disk"
docker run --rm --platform linux/arm64 -v "$BUNDLE:/r" harnessos-build-arm64 sh -c '
    set -e
    dd if=/r/harnessos-arm64.img of=/tmp/esp.img bs=1M skip=1 count=64 status=none
    printf "1\n" >/tmp/smoke
    mcopy -o -i /tmp/esp.img /tmp/smoke ::/SMOKE
    dd if=/tmp/esp.img of=/r/harnessos-arm64.img bs=1M seek=1 conv=notrunc status=none'

log "release: SMOKE boot"
set +e
( cd "$BUNDLE" && SMOKE=1 MODE=disk ACCEL="${ACCEL:-auto}" timeout 600 ./run.sh ) >"$WORK/smoke.log" 2>&1
status=$?
set -e
grep -q "HARNESSOS_READY" "$WORK/smoke.log" \
    || { tail -n 60 "$WORK/smoke.log" >&2; die "released disk did not reach readiness (status $status)"; }
log "ARM64 beta release PASS: verify + SMOKE; log: $WORK/smoke.log"
