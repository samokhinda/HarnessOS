#!/usr/bin/env bash
# Validate a production trust-root directory. Development keys live in
# image/agents and must never be used for a production release.
# Usage: scripts/check-production-trust.sh <trust-dir>
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TRUST="${1:?usage: check-production-trust.sh <trust-dir>}"

fail() { echo "production-trust: $*" >&2; exit 1; }
[ -d "$TRUST" ] || fail "missing trust directory: $TRUST"

for kind in agent tool runtime; do
    file="$TRUST/$kind.pub"
    [ -f "$file" ] || fail "missing $kind.pub"
    value="$(tr -d '[:space:]' < "$file")"
    printf '%s' "$value" | grep -Eq '^[0-9a-f]{64}$' \
        || fail "$kind.pub is not a 32-byte lowercase hex public key"
    if [ -f "$REPO_ROOT/image/agents/$kind.pub" ] \
        && cmp -s "$file" "$REPO_ROOT/image/agents/$kind.pub"; then
        fail "$kind.pub is the development key; use a separate production key"
    fi
done

for name in update update-next; do
    file="$TRUST/$name.pub"
    [ -f "$file" ] || continue
    value="$(tr -d '[:space:]' < "$file")"
    printf '%s' "$value" | grep -Eq '^[0-9a-f]{64}$' \
        || fail "$name.pub is not a 32-byte lowercase hex public key"
done

if find "$TRUST" -maxdepth 1 -type f \
    \( -name '*.key' -o -name '*.pem' -o -name '*.seed' -o -name '*-dev.seed' \) | grep -q .; then
    fail "private/seed material is present in the trust directory"
fi

echo "production-trust: OK ($TRUST)"
