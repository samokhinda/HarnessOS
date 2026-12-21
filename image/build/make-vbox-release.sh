#!/usr/bin/env bash
# Publish the VirtualBox raw image as a separate release artifact.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
require_linux
need_cmd sha256sum
VERSION="$(versions_get harnessos_version)"
OUT="$REPO_ROOT/image/out/harnessos-vbox.img"
DIST="${DIST_DIR:-$REPO_ROOT/dist}"
NAME="harnessos-vbox-$VERSION.img"
[ -f "$OUT" ] || die "missing $OUT (run make vbox-image)"
mkdir -p "$DIST"
cp "$OUT" "$DIST/$NAME"
(cd "$DIST" && sha256sum "$NAME" | awk '{print $1}' > "$NAME.sha256")
log "vbox artifact: $DIST/$NAME ($(du -h "$DIST/$NAME" | cut -f1))"
log "sha256: $(cat "$DIST/$NAME.sha256")"
