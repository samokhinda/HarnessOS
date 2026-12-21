#!/usr/bin/env bash
# Publish the bootable ISO installer as a release artifact.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
require_linux
need_cmd sha256sum
VERSION="$(versions_get harnessos_version)"
OUT="$REPO_ROOT/image/out/installer.iso"
DIST="${DIST_DIR:-$REPO_ROOT/dist}"
NAME="harnessos-installer-$VERSION.iso"
[ -f "$OUT" ] || die "missing $OUT (run make installer-iso)"
mkdir -p "$DIST"
cp "$OUT" "$DIST/$NAME"
(cd "$DIST" && sha256sum "$NAME" | awk '{print $1}' > "$NAME.sha256")
log "ISO artifact: $DIST/$NAME ($(du -h "$DIST/$NAME" | cut -f1))"
log "sha256: $(cat "$DIST/$NAME.sha256")"
