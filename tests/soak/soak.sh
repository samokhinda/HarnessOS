#!/usr/bin/env bash
# Short stability soak: hammer toold with tool calls and report failures/RSS.
#
# Requires: built binaries (make binaries), built slots (make slots).
# Env:
#   ITER=200                  number of tool calls
#   TOOLD_ALLOW_UNSANDBOXED=0 run with the real sandbox (needs landlock/cgroups)
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"

ITER="${ITER:-200}"
TOOLD="./target/release/toold"
HARNESSCTL="./target/release/harnessctl"
TOOLS_SRC="image/out/rootfs-a/usr/lib/harness/tools"

if [ ! -x "$TOOLD" ] || [ ! -x "$HARNESSCTL" ]; then
    echo "soak: build binaries first (make binaries)" >&2
    exit 1
fi
if [ ! -d "$TOOLS_SRC" ]; then
    echo "soak: slots not built (make slots)" >&2
    exit 1
fi

TMP="$(mktemp -d)"
cleanup() {
    kill "$TPID" 2>/dev/null || true
    rm -rf "$TMP"
}
trap cleanup EXIT

cp -a "$TOOLS_SRC" "$TMP/tools"
export HARNESSOS_TOOLS_SYSTEM_DIR="$TMP/tools"
export HARNESSOS_TOOLS_USER_DIR="$TMP/user"
export HARNESSOS_TOOLD_SOCKET="$TMP/tools.sock"
TOOLD_ALLOW_UNSANDBOXED="${TOOLD_ALLOW_UNSANDBOXED:-1}" "$TOOLD" >"$TMP/toold.log" 2>&1 &
TPID=$!
sleep 1

fail=0
for _ in $(seq 1 "$ITER"); do
    if ! out="$("$HARNESSCTL" tool-call calc '{"expression":"17*23"}' 2>/dev/null)"; then
        fail=$((fail + 1))
        continue
    fi
    echo "$out" | grep -q '"text": "391"' || fail=$((fail + 1))
done

rss="$(awk '/VmRSS/{print $2}' "/proc/$TPID/status" 2>/dev/null || echo 0)"
threads="$(awk '/Threads/{print $2}' "/proc/$TPID/status" 2>/dev/null || echo 0)"
echo "soak: iterations=$ITER failures=$fail toold_rss_kb=$rss threads=$threads"
if [ "$fail" -ne 0 ]; then
    echo "soak: FAIL" >&2
    exit 1
fi
echo "soak: PASS"
