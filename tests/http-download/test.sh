#!/usr/bin/env bash
# End-to-end http.download integration test through toold and its CONNECT proxy.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"

TOOLD="./target/release/toold"
HARNESSCTL="./target/release/harnessctl"
TOOL="tools/http-download/target/release/http-download"
[ -x "$TOOLD" ] || { echo "http-download: build harness binaries first"; exit 1; }
[ -x "$HARNESSCTL" ] || { echo "http-download: harnessctl missing"; exit 1; }
[ -x "$TOOL" ] || cargo build --release --manifest-path tools/http-download/Cargo.toml >/dev/null

PORT="${HTTP_DOWNLOAD_PORT:-18775}"
TMP="$(mktemp -d)"
WORK="$REPO_ROOT/.http-download-test-$$"
TPID=""
SPID=""
cleanup() {
    [ -n "$TPID" ] && kill "$TPID" 2>/dev/null || true
    [ -n "$SPID" ] && kill "$SPID" 2>/dev/null || true
    rm -rf "$TMP" "$WORK"
}
trap cleanup EXIT

mkdir -p "$TMP/www" "$TMP/tools/http.download" "$TMP/user" "$WORK"
printf 'hello-download' > "$TMP/www/ok.txt"
python3 - "$PORT" "$TMP/www" >"$TMP/http.log" 2>&1 <<'PY' &
import hashlib, os, sys
from http.server import BaseHTTPRequestHandler, HTTPServer
port = int(sys.argv[1]); root = sys.argv[2]
class H(BaseHTTPRequestHandler):
    def log_message(self, *_args): pass
    def do_GET(self):
        if self.path == "/ok.txt":
            body = ("hello-download" + "\n").encode(); ctype = "text/plain"
        elif self.path == "/redirect-same":
            self.send_response(302); self.send_header("Location", "/ok.txt"); self.end_headers(); return
        elif self.path == "/redirect-cross":
            self.send_response(302); self.send_header("Location", f"http://localhost:{port}/ok.txt"); self.end_headers(); return
        elif self.path == "/missing":
            self.send_response(404); self.end_headers(); self.wfile.write(b"missing"); return
        elif self.path == "/big.bin":
            body = b"A" * (2 * 1024 * 1024); ctype = "application/octet-stream"
        else:
            self.send_response(404); self.end_headers(); return
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers(); self.wfile.write(body)
HTTPServer(("127.0.0.1", port), H).serve_forever()
PY
SPID=$!
sleep 1

cp "$TOOL" "$TMP/tools/http.download/http-download"
cp tools/http-download/tool.toml "$TMP/tools/http.download/tool.toml"
sed "s|^allow_net = .*|allow_net = [\"127.0.0.1:$PORT\"]|" harness.toml > "$TMP/harness.toml"
export HARNESSOS_CONFIG="$TMP/harness.toml"
export HARNESSOS_TOOLS_SYSTEM_DIR="$TMP/tools"
export HARNESSOS_TOOLS_USER_DIR="$TMP/user"
export HARNESSOS_TOOLD_SOCKET="$TMP/tools.sock"
export TOOLD_ALLOW_UNSANDBOXED=1
"$TOOLD" >"$TMP/toold.log" 2>&1 &
TPID=$!
sleep 1

call() {
    "$HARNESSCTL" tool-call http.download "$1"
}
field() {
    python3 -c 'import json,sys; print(json.loads(json.load(sys.stdin)["content"][0]["text"])[sys.argv[1]])' "$1"
}

echo "http-download: success"
OUT="$(call "{\"url\":\"http://127.0.0.1:$PORT/ok.txt\",\"path\":\"$WORK/ok.txt\"}")"
[ "$(echo "$OUT" | field bytes)" = "15" ] || { echo "$OUT" >&2; exit 1; }
grep -qx 'hello-download' "$WORK/ok.txt" || { echo "content mismatch" >&2; exit 1; }
SHA="$(python3 -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest())' "$WORK/ok.txt")"
[ "$(echo "$OUT" | field sha256)" = "$SHA" ] || { echo "digest missing: $OUT" >&2; exit 1; }

echo "http-download: same-origin redirect"
OUT="$(call "{\"url\":\"http://127.0.0.1:$PORT/redirect-same\",\"path\":\"$WORK/redirect.txt\"}")"
grep -qx 'hello-download' "$WORK/redirect.txt" || { echo "$OUT" >&2; exit 1; }

echo "http-download: cross-origin redirect denied"
if OUT="$(call "{\"url\":\"http://127.0.0.1:$PORT/redirect-cross\",\"path\":\"$WORK/cross.txt\"}" 2>&1)"; then
    echo "cross-origin redirect unexpectedly succeeded: $OUT" >&2; exit 1
fi
test ! -e "$WORK/cross.txt"

echo "http-download: quota"
if OUT="$(call "{\"url\":\"http://127.0.0.1:$PORT/big.bin\",\"path\":\"$WORK/big.bin\",\"max_bytes\":1024}" 2>&1)"; then
    echo "quota unexpectedly succeeded: $OUT" >&2; exit 1
fi
test ! -e "$WORK/big.bin"

echo "http-download: sha256"
SHA_OK="$(python3 -c 'import hashlib; print(hashlib.sha256(b"hello-download\n").hexdigest())')"
OUT="$(call "{\"url\":\"http://127.0.0.1:$PORT/ok.txt\",\"path\":\"$WORK/sha.txt\",\"sha256\":\"$SHA_OK\"}")"
[ "$(echo "$OUT" | field sha256)" = "$SHA_OK" ] || { echo "$OUT" >&2; exit 1; }
if OUT="$(call "{\"url\":\"http://127.0.0.1:$PORT/ok.txt\",\"path\":\"$WORK/bad-sha.txt\",\"sha256\":\"$(printf '0%.0s' {1..64})\"}" 2>&1)"; then
    echo "bad sha unexpectedly succeeded: $OUT" >&2; exit 1
fi
test ! -e "$WORK/bad-sha.txt"

echo "http-download: no overwrite by default"
if OUT="$(call "{\"url\":\"http://127.0.0.1:$PORT/ok.txt\",\"path\":\"$WORK/ok.txt\"}" 2>&1)"; then
    echo "existing destination unexpectedly overwritten: $OUT" >&2; exit 1
fi
echo "http-download: non-2xx"
if OUT="$(call "{\"url\":\"http://127.0.0.1:$PORT/missing\",\"path\":\"$WORK/missing.txt\"}" 2>&1)"; then
    echo "404 unexpectedly succeeded: $OUT" >&2; exit 1
fi

echo "http-download: outside /work denied"
if OUT="$(call "{\"url\":\"http://127.0.0.1:$PORT/ok.txt\",\"path\":\"/etc/evil\"}" 2>&1)"; then
    echo "outside /work unexpectedly succeeded: $OUT" >&2; exit 1
fi
if OUT="$(call "{\"url\":\"http://127.0.0.1:$PORT/ok.txt\",\"path\":\"/work/../x\"}" 2>&1)"; then
    echo "traversal unexpectedly succeeded: $OUT" >&2; exit 1
fi

echo "http-download: non-allowlisted host"
if OUT="$(call "{\"url\":\"http://127.0.0.1:1/nope\",\"path\":\"$WORK/nope\"}" 2>&1)"; then
    echo "non-allowlisted fetch unexpectedly succeeded: $OUT" >&2; exit 1
fi

echo "http-download: PASS"
