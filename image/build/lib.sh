#!/usr/bin/env bash
# Shared helpers for HarnessOS image scripts.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BUILD_DIR="${BUILD_DIR:-$REPO_ROOT/build}"
OUT_DIR="${OUT_DIR:-$REPO_ROOT/image/out}"
CACHE_DIR="${CACHE_DIR:-$BUILD_DIR/cache}"

log()  { printf '\033[1;34m[harnessos]\033[0m %s\n' "$*" >&2; }
warn() { printf '\033[1;33m[harnessos]\033[0m %s\n' "$*" >&2; }
die()  { printf '\033[1;31m[harnessos]\033[0m %s\n' "$*" >&2; exit 1; }

need_cmd() {
    command -v "$1" >/dev/null 2>&1 || die "missing command: $1"
}

require_linux() {
    case "$(uname -s)" in
        Linux) ;;
        *) die "this script needs Linux: on macOS run 'make docker-build'" ;;
    esac
}

skip_if_present() {
    local path="$1" label="$2"
    if [ -e "$path" ] && [ "${FORCE:-0}" != "1" ]; then
        log "$label exists: $path (set FORCE=1 to rebuild)"
        exit 0
    fi
}

# Read a pinned value from versions.toml (flat `key = "value"` file).
versions_get() {
    local key="$1" file="${2:-$REPO_ROOT/versions.toml}"
    [ -f "$file" ] || return 1
    sed -n "s/^[[:space:]]*${key}[[:space:]]*=[[:space:]]*\"\(.*\)\"[[:space:]]*\$/\1/p" "$file" | head -n 1
}

# Verify sha256 of a file; `expected` empty means "not verified".
verify_sha256() {
    local file="$1" expected="$2" label="${3:-file}"
    if [ -z "$expected" ]; then
        warn "no sha256 pinned for $label"
        return 0
    fi
    command -v sha256sum >/dev/null 2>&1 || die "sha256sum is required to verify $label"
    local actual
    actual="$(sha256sum "$file" | awk '{print $1}')"
    if [ "$actual" != "$expected" ]; then
        die "sha256 mismatch for $label: expected $expected, got $actual ($file)"
    fi
    log "$label sha256 OK"
}

mkdir -p "$BUILD_DIR" "$OUT_DIR" "$CACHE_DIR"
