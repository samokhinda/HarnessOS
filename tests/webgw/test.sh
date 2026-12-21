#!/usr/bin/env bash
# webgw integration: mock Search API, Unix socket protocol, key isolation.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"
WEBGW="./target/release/webgw"
[ -x "$WEBGW" ] || { echo "webgw: build harness binaries first"; exit 1; }
PORT="${WEBGW_TEST_PORT:-18777}"
TMP="$(mktemp -d)"
WPID=""
SPID=""
cleanup() {
    [ -n "$WPID" ] && kill "$WPID" 2>/dev/null || true
    [ -n "$SPID" ] && kill "$SPID" 2>/dev/null || true
    rm -rf "$TMP"
}
trap cleanup EXIT

printf 'test-secret-key\n' > "$TMP/key"
cat > "$TMP/config.json" <<EOF
{
  "default": "test",
  "profiles": {
    "test": {
      "provider": "Test Search",
      "base_url": "http://127.0.0.1:$PORT/v1/tools",
      "key_file": "$TMP/key",
      "allow_host": "127.0.0.1:$PORT",
      "timeout_s": 10,
      "search_requests_per_second": 100,
      "data_egress": true
    }
  }
}
EOF
python3 - "$PORT" >"$TMP/server.log" 2>&1 <<'PY' &
import json, sys
from http.server import BaseHTTPRequestHandler, HTTPServer
port = int(sys.argv[1])
class H(BaseHTTPRequestHandler):
    def log_message(self, *_args): pass
    def do_POST(self):
        if self.path != "/v1/tools/search":
            self.send_response(404); self.end_headers(); return
        if self.headers.get("Authorization") != "Bearer test-secret-key":
            self.send_response(401); self.end_headers(); return
        length = int(self.headers.get("Content-Length", "0"))
        self.rfile.read(length)
        body = json.dumps({"results": [
            {"url": "https://example.com/a", "title": "A", "snippet": "snippet", "summary": "summary text", "date": "2026-01-01"},
            {"url": "https://example.com/b", "title": "B", "snippet": "second", "summary": None, "date": None},
        ]}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers(); self.wfile.write(body)
HTTPServer(("127.0.0.1", port), H).serve_forever()
PY
SPID=$!
sleep 1

HARNESSOS_WEBGW_CONFIG="$TMP/config.json" \
HARNESSOS_WEBGW_PROFILES="$TMP/no-profiles.json" \
HARNESSOS_WEBGW_SOCKET="$TMP/webgw.sock" \
"$WEBGW" >"$TMP/webgw.log" 2>&1 &
WPID=$!
sleep 1

python3 - "$TMP/webgw.sock" >"$TMP/client.out" <<'PY'
import json, socket, sys
sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
sock.connect(sys.argv[1])
sock.sendall((json.dumps({"jsonrpc":"2.0","id":1,"method":"search","params":{"queries":["rust"],"max_results":5}})+"\n").encode())
f = sock.makefile("r")
reply = json.loads(f.readline())
assert "result" in reply, reply
text = reply["result"]["text"]
assert "External web content follows" in text, text
assert "https://example.com/a" in text, text
assert "test-secret-key" not in json.dumps(reply), "key leaked"
assert reply["result"]["sources"][0]["summary"] == "summary text", reply
sock.close()

sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
sock.connect(sys.argv[1])
sock.sendall((json.dumps({"jsonrpc":"2.0","id":2,"method":"search","params":{"queries":[],"max_results":5}})+"\n").encode())
reply = json.loads(sock.makefile("r").readline())
assert "error" in reply, reply
sock.close()
print("webgw: PASS")
PY
cat "$TMP/client.out"
