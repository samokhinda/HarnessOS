#!/usr/bin/env bash
# x86_64 release gate: verify bundle, SBOM hashes, signature, and SMOKE boot.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../../image/build/lib.sh"

VERSION="$(versions_get harnessos_version || echo unknown)"
DIST="${DIST_DIR:-$REPO_ROOT/dist}"
TARBALL="$DIST/harnessos-$VERSION.tar.gz"
"$REPO_ROOT/tests/release/reproducible.sh"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

[ -f "$TARBALL" ] || die "missing $TARBALL (run make release)"
if [ -n "${RELEASE_PUBKEY:-}" ]; then
    [ -f "$TARBALL.sig" ] || die "missing $TARBALL.sig (set SIGNING_KEY for make release)"
    "$REPO_ROOT/scripts/verify-release-signature.sh" "$TARBALL" "$RELEASE_PUBKEY"
    cp "$TARBALL" "$WORK/tampered.tar.gz"
    printf 'tamper' >> "$WORK/tampered.tar.gz"
    cp "$TARBALL.sig" "$WORK/tampered.tar.gz.sig"
    if "$REPO_ROOT/scripts/verify-release-signature.sh" "$WORK/tampered.tar.gz" "$RELEASE_PUBKEY" >/dev/null 2>&1; then
        die "tampered release tarball passed signature verification"
    fi
    log "release: signature verified (and tamper rejected)"
fi

tar -C "$WORK" -xzf "$TARBALL"
BUNDLE="$WORK/harnessos-$VERSION"
[ -d "$BUNDLE" ] || die "bundle root not found in $TARBALL"
( cd "$BUNDLE" && ./verify.sh )

python3 - "$BUNDLE" <<'PY'
import hashlib, json, os, sys
bundle = sys.argv[1]
sbom = json.load(open(os.path.join(bundle, "sbom.json")))
assert sbom.get("schema") == "harnessos-sbom/1", sbom.get("schema")
trust_entries = [p for p in sbom["packages"] if p.get("type") == "trust"]
assert {p["name"].rsplit("/", 1)[-1] for p in trust_entries} >= {"agent.pub", "tool.pub", "runtime.pub"}, trust_entries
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

log "release: SMOKE boot"
set +e
( cd "$BUNDLE" && SMOKE=1 timeout 600 ./run.sh ) >"$WORK/smoke.log" 2>&1
status=$?
set -e
grep -q "HARNESSOS_SMOKE: harnessd=ready" "$WORK/smoke.log" \
    || { tail -n 80 "$WORK/smoke.log" >&2; die "released disk did not reach smoke readiness (status $status)"; }
log "x86_64 release PASS: verify + SBOM + signature + SMOKE"
