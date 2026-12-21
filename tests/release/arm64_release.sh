#!/usr/bin/env bash
# ARM64 beta release gate: bundle verify + SMOKE boot of the bundled disk.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../../image/build/lib.sh"

VERSION="$(versions_get harnessos_version || echo unknown)"
DIST="${DIST_DIR:-$REPO_ROOT/dist}"
TARBALL="$DIST/harnessos-arm64-$VERSION.tar.gz"
WORK="$REPO_ROOT/image/out-arm64/release-test"

[ -f "$TARBALL" ] || die "missing $TARBALL (run make arm64-release)"
rm -rf "$WORK"; mkdir -p "$WORK"
tar -C "$WORK" -xzf "$TARBALL"
BUNDLE="$WORK/harnessos-arm64-$VERSION"
[ -d "$BUNDLE" ] || die "bundle root not found in $TARBALL"

log "release: verify bundle"
( cd "$BUNDLE" && ./verify.sh )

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
