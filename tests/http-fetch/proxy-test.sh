#!/usr/bin/env bash
# http.fetch through the toold CONNECT proxy (transport test; netns itself
# requires landlock/unshare and is exercised in the guest).
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"
TOOLD="./target/release/toold"; HARNESSCTL="./target/release/harnessctl"
TOOL="tools/http-fetch/target/release/http-fetch"
[ -x "$TOOLD" ] || exit 1
[ -x "$TOOL" ] || cargo build --release --manifest-path tools/http-fetch/Cargo.toml >/dev/null
PORT="${HTTP_FETCH_PORT:-18772}"
TMP="$(mktemp -d)"; TPID=""; SPID=""
cleanup() { [ -n "$TPID" ] && kill "$TPID" 2>/dev/null || true; [ -n "$SPID" ] && kill "$SPID" 2>/dev/null || true; rm -rf "$TMP"; }
trap cleanup EXIT
mkdir -p "$TMP/www" "$TMP/tools/http.fetch" "$TMP/user"
echo "hello-proxy" > "$TMP/www/ok.txt"
cp "$TOOL" "$TMP/tools/http.fetch/http-fetch"
cp tools/http-fetch/tool.toml "$TMP/tools/http.fetch/tool.toml"
python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$TMP/www" >"$TMP/http.log" 2>&1 &
SPID=$!
sleep 1
sed "s|^allow_net = .*|allow_net = [\"127.0.0.1:$PORT\"]|" harness.toml > "$TMP/harness.toml"
export HARNESSOS_CONFIG="$TMP/harness.toml" HARNESSOS_TOOLS_SYSTEM_DIR="$TMP/tools" \
       HARNESSOS_TOOLS_USER_DIR="$TMP/user" HARNESSOS_TOOLD_SOCKET="$TMP/tools.sock"
export TOOLD_ALLOW_UNSANDBOXED=1
"$TOOLD" >"$TMP/toold.log" 2>&1 &
TPID=$!
sleep 1
OUT="$(printf '%s\n' "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"http.fetch\",\"arguments\":{\"url\":\"http://127.0.0.1:$PORT/ok.txt\"}}}" \
    | HARNESSOS_HTTP_PROXY=/run/harness-netproxy.sock TOOLD_CHILD_ALLOW_NET="127.0.0.1:$PORT" "$TOOL")"
echo "$OUT" | grep -q "hello-proxy" || { echo "proxy: FAIL $OUT"; cat "$TMP/toold.log"; exit 1; }
echo "proxy: PASS (CONNECT proxy + allowlist)"
