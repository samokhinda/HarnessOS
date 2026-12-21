#!/usr/bin/env bash
# TLS policy test for http.fetch (hermetic, no external network):
#   - a CA-signed local HTTPS server is accepted with HARNESSOS_TLS_CA_FILE
#   - the same server is rejected as unknown issuer without the CA
#   - hostname verification rejects a cert that does not match the URL host
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"

TOOLD="./target/release/toold"
HARNESSCTL="./target/release/harnessctl"
TOOL="tools/http-fetch/target/release/http-fetch"
[ -x "$TOOLD" ] || { echo "tls: build harness binaries first (make binaries)"; exit 1; }
[ -x "$HARNESSCTL" ] || { echo "tls: harnessctl missing"; exit 1; }
[ -x "$TOOL" ] || cargo build --release --manifest-path tools/http-fetch/Cargo.toml >/dev/null

PORT="${TLS_TEST_PORT:-18766}"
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
echo "hello-tls" > "$TMP/www/ok.txt"
cp "$TOOL" "$TMP/tools/http.fetch/http-fetch"
cp tools/http-fetch/tool.toml "$TMP/tools/http.fetch/tool.toml"

# Local CA + server certificate for 127.0.0.1 (IP SAN).
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -sha256 \
    -keyout "$TMP/ca.key" -out "$TMP/ca.pem" \
    -subj "/CN=HarnessOS Test CA" \
    -addext "basicConstraints=critical,CA:TRUE" >/dev/null 2>&1
openssl req -newkey rsa:2048 -nodes -keyout "$TMP/server.key" -out "$TMP/server.csr" \
    -subj "/CN=127.0.0.1" >/dev/null 2>&1
printf "subjectAltName=IP:127.0.0.1\nbasicConstraints=CA:FALSE\n" > "$TMP/server.ext"
openssl x509 -req -in "$TMP/server.csr" -CA "$TMP/ca.pem" -CAkey "$TMP/ca.key" \
    -CAcreateserial -days 1 -sha256 -extfile "$TMP/server.ext" \
    -out "$TMP/server.pem" >/dev/null 2>&1

python3 - "$PORT" "$TMP" <<'PY' &
import http.server
import ssl
import sys

port = int(sys.argv[1])
root = sys.argv[2]
handler = lambda *args, **kwargs: http.server.SimpleHTTPRequestHandler(
    *args, directory=root + "/www", **kwargs
)
httpd = http.server.HTTPServer(("127.0.0.1", port), handler)
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain(root + "/server.pem", root + "/server.key")
httpd.socket = context.wrap_socket(httpd.socket, server_side=True)
httpd.serve_forever()
PY
SPID=$!
sleep 1

start_toold() {
    [ -n "$TPID" ] && kill "$TPID" 2>/dev/null || true
    sleep 0.3
    "$TOOLD" >"$TMP/toold.log" 2>&1 &
    TPID=$!
    sleep 1
}

export HARNESSOS_TOOLS_SYSTEM_DIR="$TMP/tools"
export HARNESSOS_TOOLS_USER_DIR="$TMP/user"
export HARNESSOS_TOOLD_SOCKET="$TMP/tools.sock"
export TOOLD_ALLOW_UNSANDBOXED=1
sed "s|^allow_net = .*|allow_net = [\"127.0.0.1:$PORT\", \"localhost:$PORT\"]|" \
    harness.toml > "$TMP/harness.toml"
export HARNESSOS_CONFIG="$TMP/harness.toml"

echo "tls: CA-signed server must be rejected without the CA"
unset HARNESSOS_TLS_CA_FILE
start_toold
if DENIED="$("$HARNESSCTL" tool-call http.fetch "{\"url\":\"https://127.0.0.1:$PORT/ok.txt\"}" 2>&1)"; then
    echo "tls: SECURITY FAILURE: untrusted CA was accepted" >&2
    echo "$DENIED" >&2
    exit 1
fi
echo "$DENIED" | grep -qiE "certificate|UnknownIssuer|tls" || {
    echo "tls: unexpected certificate error:" >&2
    echo "$DENIED" >&2
    exit 1
}

echo "tls: CA-signed server must be accepted with HARNESSOS_TLS_CA_FILE"
export HARNESSOS_TLS_CA_FILE="$TMP/ca.pem"
start_toold
ALLOWED="$("$HARNESSCTL" tool-call http.fetch "{\"url\":\"https://127.0.0.1:$PORT/ok.txt\"}")"
echo "$ALLOWED" | grep -q "hello-tls" || {
    echo "tls: trusted HTTPS fetch failed:" >&2
    echo "$ALLOWED" >&2
    cat "$TMP/toold.log" >&2
    exit 1
}

echo "tls: hostname mismatch must be rejected"
if WRONG="$("$HARNESSCTL" tool-call http.fetch "{\"url\":\"https://localhost:$PORT/ok.txt\"}" 2>&1)"; then
    echo "tls: SECURITY FAILURE: hostname mismatch was accepted" >&2
    echo "$WRONG" >&2
    exit 1
fi
echo "$WRONG" | grep -qiE "certificate|NotValidForName|tls" || {
    echo "tls: unexpected hostname error:" >&2
    echo "$WRONG" >&2
    exit 1
}

echo "tls: PASS"
