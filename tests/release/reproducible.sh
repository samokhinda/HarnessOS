#!/usr/bin/env bash
# Reproducible release tarball check (normalized mtime/order/gzip header).
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/src/bundle/sub"
printf 'one\n' > "$TMP/src/bundle/a.txt"
printf 'two\n' > "$TMP/src/bundle/sub/b.txt"
chmod 0755 "$TMP/src/bundle/sub/b.txt"
python3 "$REPO_ROOT/scripts/make-release-tar.py" "$TMP/src" bundle "$TMP/one.tar.gz"
sleep 1
touch "$TMP/src/bundle/a.txt"
python3 "$REPO_ROOT/scripts/make-release-tar.py" "$TMP/src" bundle "$TMP/two.tar.gz"
cmp "$TMP/one.tar.gz" "$TMP/two.tar.gz"
echo "reproducible: PASS (tarball bytes identical)"
