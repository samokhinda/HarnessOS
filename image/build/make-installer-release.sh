#!/usr/bin/env bash
# Publish the bootable installer media as a separate release artifact.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
require_linux
need_cmd sha256sum
VERSION="$(versions_get harnessos_version)"
OUT="$REPO_ROOT/image/out/installer.img"
DIST="${DIST_DIR:-$REPO_ROOT/dist}"
NAME="harnessos-installer-$VERSION.img"
[ -f "$OUT" ] || die "missing $OUT (run make installer-media)"
mkdir -p "$DIST"
cp "$OUT" "$DIST/$NAME"
(cd "$DIST" && sha256sum "$NAME" | awk '{print $1}' > "$NAME.sha256")
log "installer artifact: $DIST/$NAME ($(du -h "$DIST/$NAME" | cut -f1))"
log "sha256: $(cat "$DIST/$NAME.sha256")"
