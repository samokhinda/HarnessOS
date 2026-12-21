#!/usr/bin/env bash
# http.fetch integration test: allowlisted host works, others are denied.
#
# Runs toold in the dev container (unsandboxed) with a temporary config whose
# allow_net contains only 127.0.0.1:<test-port>.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"

TOOLD="./target/release/toold"
HARNESSCTL="./target/release/harnessctl"
TOOL="tools/http-fetch/target/release/http-fetch"
[ -x "$TOOLD" ] || { echo "http-fetch: build harness binaries first (make binaries)"; exit 1; }
[ -x "$HARNESSCTL" ] || { echo "http-fetch: harnessctl missing"; exit 1; }
[ -x "$TOOL" ] || cargo build --release --manifest-path tools/http-fetch/Cargo.toml >/dev/null

PORT="${HTTP_FETCH_PORT:-18765}"
TMP="$(mktemp -d)"
TPID=""
SPID=""
cleanup() {
    [ -n "$TPID" ] && kill "$TPID" 2>/dev/null || true
    [ -n "$SPID" ] && kill "$SPID" 2>/dev/null || true
    rm -rf "$TMP"
}
trap cleanup EXIT

mkdir -p "$TMP/www" "$TMP/tools/http.fetch" "$TMP/user"
echo "hello-http-fetch" > "$TMP/www/ok.txt"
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
export TOOLD_ALLOW_UNSANDBOXED=1
"$TOOLD" >"$TMP/toold.log" 2>&1 &
TPID=$!
sleep 1

echo "http-fetch: allowlisted host"
ALLOWED="$("$HARNESSCTL" tool-call http.fetch "{\"url\":\"http://127.0.0.1:$PORT/ok.txt\"}")"
echo "$ALLOWED" | grep -q "hello-http-fetch" || {
    echo "http-fetch: allowlisted fetch failed:" >&2
    echo "$ALLOWED" >&2
    cat "$TMP/toold.log" >&2
    exit 1
}

echo "http-fetch: non-allowlisted host must be denied"
if DENIED="$("$HARNESSCTL" tool-call http.fetch '{"url":"http://127.0.0.1:1/nope"}' 2>&1)"; then
    echo "http-fetch: SECURITY FAILURE: non-allowlisted fetch succeeded" >&2
    echo "$DENIED" >&2
    exit 1
fi
echo "$DENIED" | grep -qi "not allowlisted" || {
    echo "http-fetch: unexpected denial error:" >&2
    echo "$DENIED" >&2
    exit 1
}

echo "http-fetch: wildcard allowlist"
kill "$TPID" 2>/dev/null || true
wait "$TPID" 2>/dev/null || true
sed "s|^allow_net = .*|allow_net = [\"*\"]|" harness.toml > "$TMP/harness-wildcard.toml"
export HARNESSOS_CONFIG="$TMP/harness-wildcard.toml"
export HARNESSOS_TOOLD_SOCKET="$TMP/tools-wildcard.sock"
"$TOOLD" >"$TMP/toold-wildcard.log" 2>&1 &
TPID=$!
sleep 1
WILDCARD="$("$HARNESSCTL" tool-call http.fetch "{\"url\":\"http://127.0.0.1:$PORT/ok.txt\"}")"
echo "$WILDCARD" | grep -q "hello-http-fetch" || {
    echo "http-fetch: wildcard fetch failed:" >&2
    echo "$WILDCARD" >&2
    cat "$TMP/toold-wildcard.log" >&2
    exit 1
}

echo "http-fetch: PASS"
