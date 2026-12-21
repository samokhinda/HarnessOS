#!/usr/bin/env bash
# Sign release tarballs with an Ed25519 key (OpenSSL >= 3).
#   SIGNING_KEY=/secure/harnessos-signing.pem ./scripts/sign-release.sh [dist]
# Output: <tarball>.sig for each dist/*.tar.gz.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
KEY="${SIGNING_KEY:-}"
[ -n "$KEY" ] && [ -f "$KEY" ] || { echo "sign-release: set SIGNING_KEY to an Ed25519 PEM key" >&2; exit 1; }
DIST="${1:-$REPO_ROOT/dist}"
count=0
for artifact in "$DIST"/*.tar.gz "$DIST"/*.img "$DIST"/*.iso; do
    [ -f "$artifact" ] || continue
    openssl pkeyutl -sign -rawin -inkey "$KEY" -in "$artifact" -out "$artifact.sig"
    echo "signed: $artifact.sig"
    count=$((count + 1))
done
[ "$count" -gt 0 ] || { echo "sign-release: no tarballs in $DIST" >&2; exit 1; }
