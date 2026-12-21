#!/usr/bin/env bash
# Verify a release tarball signature.
#   ./scripts/verify-release-signature.sh dist/harnessos-1.9.0.tar.gz release.pub
set -euo pipefail
FILE="${1:?usage: verify-release-signature.sh <tarball> <pubkey>}"
PUB="${2:?usage: verify-release-signature.sh <tarball> <pubkey>}"
[ -f "$FILE" ] && [ -f "$PUB" ] || { echo "verify-release-signature: missing file/pubkey" >&2; exit 1; }
[ -f "$FILE.sig" ] || { echo "verify-release-signature: $FILE.sig missing" >&2; exit 1; }
openssl pkeyutl -verify -rawin -pubin -inkey "$PUB" -in "$FILE" -sigfile "$FILE.sig"
