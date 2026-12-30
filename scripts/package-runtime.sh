#!/usr/bin/env bash
# Build and sign a HarnessOS runtime package from a prepared payload directory.
# Usage: scripts/package-runtime.sh <name> <version> <payload-dir> <out.runtime>
# Env: HARNESSOS_RUNTIME_KEY_ID (default runtime),
#      HARNESSOS_RUNTIME_SEED (required), harnessctl on PATH or HARNESSCTL.
set -euo pipefail
if [ "$#" -ne 4 ]; then
  echo "usage: $0 <name> <version> <payload-dir> <out.runtime>" >&2
  exit 2
fi
name="$1"; version="$2"; payload="$3"; out="$4"
: "${HARNESSOS_RUNTIME_SEED:?HARNESSOS_RUNTIME_SEED is required}"
key_id="${HARNESSOS_RUNTIME_KEY_ID:-runtime}"
ctl="${HARNESSCTL:-harnessctl}"
[ -d "$payload" ] || { echo "payload dir not found: $payload" >&2; exit 1; }
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
cp -R "$payload/." "$tmp/"
printf '{"name":"%s","version":"%s"}\n' "$name" "$version" > "$tmp/runtime.json"
tar -czf "$out" -C "$tmp" .
"$ctl" pkg sign runtime "$out" --key-id "$key_id" --seed "$HARNESSOS_RUNTIME_SEED" >/dev/null
echo "signed runtime package: $out (key $key_id)"
