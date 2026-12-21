#!/usr/bin/env bash
# Sandboxed network tool: empty netns + toold HTTP CONNECT proxy + allowlist.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"
TOOLD="./target/release/toold"
HARNESSCTL="./target/release/harnessctl"
TOOL="tools/http-fetch/target/release/http-fetch"
[ -x "$TOOLD" ] || { echo "netns: build harness binaries first"; exit 1; }
[ -x "$TOOL" ] || cargo build --release --manifest-path tools/http-fetch/Cargo.toml >/dev/null

PORT="${HTTP_FETCH_PORT:-18770}"
TMP="$(mktemp -d)"; TPID=""; SPID=""
cleanup() { [ -n "$TPID" ] && kill "$TPID" 2>/dev/null || true; [ -n "$SPID" ] && kill "$SPID" 2>/dev/null || true; rm -rf "$TMP"; }
trap cleanup EXIT
mkdir -p "$TMP/www" "$TMP/tools/http.fetch" "$TMP/user"
echo "hello-netns" > "$TMP/www/ok.txt"
cp "$TOOL" "$TMP/tools/http.fetch/http-fetch"
cp tools/http-fetch/tool.toml "$TMP/tools/http.fetch/tool.toml"
python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$TMP/www" >"$TMP/http.log" 2>&1 &
SPID=$!
sleep 1
sed "s|^allow_net = .*|allow_net = [\"127.0.0.1:$PORT\"]|" harness.toml > "$TMP/harness.toml"
export HARNESSOS_CONFIG="$TMP/harness.toml"
export HARNESSOS_TOOLS_SYSTEM_DIR="$TMP/tools"
export HARNESSOS_TOOLS_USER_DIR="$TMP/user"
export HARNESSOS_TOOLD_SOCKET="$TMP/tools.sock"
# Deliberately sandboxed: network tools get an empty netns and use the proxy.
unset TOOLD_ALLOW_UNSANDBOXED
"$TOOLD" >"$TMP/toold.log" 2>&1 &
TPID=$!
sleep 1
OUT="$("$HARNESSCTL" tool-call http.fetch "{\"url\":\"http://127.0.0.1:$PORT/ok.txt\"}")"
echo "$OUT" | grep -q "hello-netns" || {
    echo "netns: sandboxed fetch failed:" >&2; echo "$OUT" >&2; cat "$TMP/toold.log" >&2; exit 1
}
echo "netns: PASS (empty netns + allowlisted CONNECT proxy)"
