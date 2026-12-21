#!/usr/bin/env bash
# LLM gateway integration test (hermetic):
#   local profile -> mock llama HTTP server
#   cloud profile -> mock OpenAI HTTPS server (CA-signed) with Bearer key
#   profile switch via active file, data_egress enforcement, audit event.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"

BIN="./target/release/llmgw"
[ -x "$BIN" ] || { echo "cloud-llm: build harness binaries first (make binaries)"; exit 1; }

TMP="$(mktemp -d)"
PIDS=()
cleanup() {
    for pid in "${PIDS[@]:-}"; do kill "$pid" 2>/dev/null || true; done
    rm -rf "$TMP"
}
trap cleanup EXIT

# CA + server cert for 127.0.0.1
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -sha256 \
    -keyout "$TMP/ca.key" -out "$TMP/ca.pem" \
    -subj "/CN=HarnessOS LLM Test CA" -addext "basicConstraints=critical,CA:TRUE" >/dev/null 2>&1
openssl req -newkey rsa:2048 -nodes -keyout "$TMP/server.key" -out "$TMP/server.csr" \
    -subj "/CN=127.0.0.1" >/dev/null 2>&1
printf "subjectAltName=IP:127.0.0.1\nbasicConstraints=CA:FALSE\n" > "$TMP/server.ext"
openssl x509 -req -in "$TMP/server.csr" -CA "$TMP/ca.pem" -CAkey "$TMP/ca.key" \
    -CAcreateserial -days 1 -sha256 -extfile "$TMP/server.ext" \
    -out "$TMP/server.pem" >/dev/null 2>&1
printf 'test-key-123\n' > "$TMP/key.txt"
mkdir -p "$TMP/keys"
cp "$TMP/key.txt" "$TMP/keys/cloud.key"
cp "$TMP/key.txt" "$TMP/keys/cloud-disabled.key"
for profile in anthropic gemini broken retry limited; do cp "$TMP/key.txt" "$TMP/keys/$profile.key"; done

python3 - "$TMP" <<'PY' &
import json
import ssl
import sys
import threading
import time
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

root = sys.argv[1]
seen = {"auth": None}


class Local(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path == "/health":
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", "15")
            self.end_headers()
            self.wfile.write(b'{"status":"ok"}')
        else:
            self.send_response(404)
            self.end_headers()

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        request = self.rfile.read(length)
        payload = json.loads(request or b"{}")
        if payload.get("stream"):
            events = (
                "data: " + json.dumps({"choices": [{"delta": {"content": "LOCAL-SSE"}}]}) + "\n\n"
                "data: [DONE]\n\n"
            ).encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Transfer-Encoding", "chunked")
            self.end_headers()
            self.wfile.write(("%x\r\n" % len(events)).encode() + events + b"\r\n0\r\n\r\n")
            return
        if self.path == "/completion":
            body = {"content": "LOCAL-COMPLETION", "stop": True}
        else:
            body = {"choices": [{"message": {"role": "assistant", "content": "LOCAL-ANSWER"}}]}
        data = json.dumps(body).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


class Cloud(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        payload = self.rfile.read(length)
        seen["auth"] = self.headers.get("Authorization")
        seen["payload"] = payload
        if self.path.startswith("/v1-retry"):
            seen["retry"] = seen.get("retry", 0) + 1
            if seen["retry"] == 1:
                self.send_response(500)
                self.end_headers()
                self.wfile.write(b"retry me")
                return
        if self.path.startswith("/v1-fail"):
            self.send_response(500)
            self.end_headers()
            self.wfile.write(b"upstream failure")
            return
        assert b'"messages"' in payload
        if b'"stream":true' in payload or b'"stream": true' in payload:
            events = (
                "data: " + json.dumps({"choices": [{"delta": {"content": "CLOUD-SSE"}}]}) + "\n\n"
                "data: [DONE]\n\n"
            ).encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Transfer-Encoding", "chunked")
            self.end_headers()
            self.wfile.write(("%x\r\n" % len(events)).encode() + events + b"\r\n0\r\n\r\n")
            return
        body = {"choices": [{"message": {"role": "assistant", "content": "CLOUD-ANSWER"}}]}
        data = json.dumps(body).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        self.send_response(200)
        self.end_headers()


class Anthropic(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        payload = json.loads(self.rfile.read(length))
        assert self.headers.get("x-api-key") == "test-key-123"
        assert "messages" in payload
        body = {
            "content": [{"type": "text", "text": "ANTHROPIC-ANSWER"}],
            "usage": {"input_tokens": 10, "output_tokens": 5},
        }
        data = json.dumps(body).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


class Gemini(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        payload = json.loads(self.rfile.read(length))
        assert "contents" in payload
        assert "key=test-key-123" in self.path
        body = {
            "candidates": [{"content": {"parts": [{"text": "GEMINI-ANSWER"}]}}],
            "usageMetadata": {"promptTokenCount": 7, "candidatesTokenCount": 3},
        }
        data = json.dumps(body).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def serve(server):
    server.serve_forever()


local = ThreadingHTTPServer(("127.0.0.1", 18081), Local)
cloud = ThreadingHTTPServer(("127.0.0.1", 18443), Cloud)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(root + "/server.pem", root + "/server.key")
anthropic = ThreadingHTTPServer(("127.0.0.1", 18444), Anthropic)
gemini = ThreadingHTTPServer(("127.0.0.1", 18445), Gemini)
for server in (cloud, anthropic, gemini):
    server.socket = ctx.wrap_socket(server.socket, server_side=True)
for server in (local, cloud, anthropic, gemini):
    threading.Thread(target=serve, args=(server,), daemon=True).start()

config = {
    "listen": "127.0.0.1:18080",
    "default": "local",
    "fallback": "local",
    "active_file": root + "/active",
    "profiles": {
        "local": {"kind": "local", "url": "http://127.0.0.1:18081"},
        "cloud": {
            "kind": "openai",
            "provider": "Mock Cloud",
            "base_url": "https://127.0.0.1:18443/v1",
            "model": "mock-cloud",
            "key_file": root + "/missing.key",
            "allow_host": "127.0.0.1:18443",
            "ca_file": root + "/ca.pem",
            "timeout_s": 30,
            "data_egress": True,
        },
        "anthropic": {
            "kind": "anthropic",
            "base_url": "https://127.0.0.1:18444/v1",
            "model": "claude-test",
            "key_file": root + "/missing.key",
            "allow_host": "127.0.0.1:18444",
            "ca_file": root + "/ca.pem",
            "timeout_s": 30,
            "data_egress": True,
            "input_cost_per_mtok": 3.0,
            "output_cost_per_mtok": 15.0,
        },
        "gemini": {
            "kind": "gemini",
            "base_url": "https://127.0.0.1:18445/v1beta",
            "model": "mock-gemini",
            "key_file": root + "/missing.key",
            "allow_host": "127.0.0.1:18445",
            "ca_file": root + "/ca.pem",
            "timeout_s": 30,
            "data_egress": True,
            "input_cost_per_mtok": 1.0,
            "output_cost_per_mtok": 2.0,
        },
        "retry": {
            "kind": "openai",
            "base_url": "https://127.0.0.1:18443/v1-retry",
            "model": "mock-cloud",
            "key_file": root + "/missing.key",
            "allow_host": "127.0.0.1:18443",
            "ca_file": root + "/ca.pem",
            "timeout_s": 10,
            "data_egress": True,
            "retries": 1,
            "retry_backoff_ms": 10,
        },
        "limited": {
            "kind": "openai",
            "base_url": "https://127.0.0.1:18443/v1",
            "model": "mock-cloud",
            "key_file": root + "/missing.key",
            "allow_host": "127.0.0.1:18443",
            "ca_file": root + "/ca.pem",
            "timeout_s": 10,
            "data_egress": True,
            "rate_limit_rpm": 1,
        },
        "broken": {
            "kind": "openai",
            "base_url": "https://127.0.0.1:18443/v1-fail",
            "model": "mock-cloud",
            "key_file": root + "/missing.key",
            "allow_host": "127.0.0.1:18443",
            "ca_file": root + "/ca.pem",
            "timeout_s": 10,
            "data_egress": True,
        },
        "cloud-disabled": {
            "kind": "openai",
            "base_url": "https://127.0.0.1:18443/v1",
            "model": "mock-cloud",
            "key_file": root + "/missing.key",
            "allow_host": "127.0.0.1:18443",
            "ca_file": root + "/ca.pem",
            "data_egress": False,
        },
    },
}
with open(root + "/config.json", "w") as handle:
    json.dump(config, handle)


for _ in range(50):
    try:
        urllib.request.urlopen("http://127.0.0.1:18080/health", timeout=1)
        break
    except Exception:
        time.sleep(0.2)
else:
    raise SystemExit("gateway did not start")


def post(path, body):
    request = urllib.request.Request(
        "http://127.0.0.1:18080" + path,
        data=json.dumps(body).encode(),
        headers={"Content-Type": "application/json"},
    )
    try:
        return 200, urllib.request.urlopen(request, timeout=30).read().decode()
    except urllib.error.HTTPError as error:
        return error.code, error.read().decode()


def post_stream(path, body):
    body = dict(body)
    body["stream"] = True
    request = urllib.request.Request(
        "http://127.0.0.1:18080" + path,
        data=json.dumps(body).encode(),
        headers={"Content-Type": "application/json"},
    )
    try:
        return 200, urllib.request.urlopen(request, timeout=30).read().decode()
    except urllib.error.HTTPError as error:
        return error.code, error.read().decode()


def set_active(name):
    with open(root + "/active", "w") as handle:
        handle.write(name + "\n")


local_chat = post("/v1/chat/completions", {"messages": [{"role": "user", "content": "hi"}]})
assert local_chat[0] == 200 and "LOCAL-ANSWER" in local_chat[1], local_chat
local_completion = post("/completion", {"prompt": "hi", "n_predict": 4})
assert local_completion[0] == 200 and "LOCAL-COMPLETION" in local_completion[1], local_completion

local_stream = post_stream("/v1/chat/completions", {"messages": [{"role": "user", "content": "hi"}]})
assert local_stream[0] == 200 and "LOCAL-SSE" in local_stream[1], local_stream

set_active("cloud")
cloud_chat = post("/v1/chat/completions", {"messages": [{"role": "user", "content": "secret"}]})
assert cloud_chat[0] == 200 and "CLOUD-ANSWER" in cloud_chat[1], cloud_chat
assert seen["auth"] == "Bearer test-key-123", seen["auth"]

cloud_tool = post("/v1/chat/completions", {"messages": [
    {"role": "user", "content": "calc"},
    {"role": "assistant", "content": "{\"tool\":\"calc\"}"},
    {"role": "tool", "content": "391"},
]})
assert cloud_tool[0] == 200, cloud_tool
assert b'"role": "tool"' not in seen["payload"] and b'"role":"tool"' not in seen["payload"], seen["payload"]
assert b"Tool result: 391" in seen["payload"], seen["payload"]

cloud_stream = post_stream("/v1/chat/completions", {"messages": [{"role": "user", "content": "secret"}]})
assert cloud_stream[0] == 200 and "CLOUD-SSE" in cloud_stream[1], cloud_stream

probe = json.loads(urllib.request.urlopen("http://127.0.0.1:18080/test?profile=cloud", timeout=30).read())
assert probe["ok"] is True and probe["profile"] == "cloud", probe

status = json.loads(urllib.request.urlopen("http://127.0.0.1:18080/status", timeout=10).read())
assert any(
    item["name"] == "cloud" and item.get("provider") == "Mock Cloud"
    for item in status["profiles"]
), status

try:
    retry_probe = json.loads(urllib.request.urlopen("http://127.0.0.1:18080/test?profile=retry", timeout=30).read())
except urllib.error.HTTPError as error:
    raise SystemExit("retry probe failed: " + error.read().decode())
assert retry_probe["ok"] is True, retry_probe

limited_first = urllib.request.urlopen("http://127.0.0.1:18080/test?profile=limited", timeout=30).read()
assert b'"ok":true' in limited_first
try:
    urllib.request.urlopen("http://127.0.0.1:18080/test?profile=limited", timeout=30)
    raise AssertionError("rate limit did not trigger")
except urllib.error.HTTPError as error:
    assert error.code == 429, error.code

set_active("anthropic")
anthropic_chat = post("/v1/chat/completions", {"messages": [{"role": "user", "content": "hi"}]})
assert anthropic_chat[0] == 200 and "ANTHROPIC-ANSWER" in anthropic_chat[1], anthropic_chat

set_active("gemini")
gemini_chat = post("/v1/chat/completions", {"messages": [{"role": "user", "content": "hi"}]})
assert gemini_chat[0] == 200 and "GEMINI-ANSWER" in gemini_chat[1], gemini_chat

set_active("broken")
fallback_chat = post("/v1/chat/completions", {"messages": [{"role": "user", "content": "hi"}]})
assert fallback_chat[0] == 200 and "LOCAL-ANSWER" in fallback_chat[1], fallback_chat

usage = json.loads(urllib.request.urlopen("http://127.0.0.1:18080/usage", timeout=10).read())
assert usage["anthropic"]["input_tokens"] == 10, usage
assert usage["gemini"]["output_tokens"] == 3, usage
assert usage["anthropic"]["requests"] == 1, usage

set_active("cloud-disabled")
denied = post("/v1/chat/completions", {"messages": [{"role": "user", "content": "x"}]})
assert denied[0] == 403 and "data_egress" in denied[1], denied

import time
time.sleep(0.2)
audit = open(root + "/audit.jsonl").read()
assert "llm.request" in audit and "cloud" in audit and "ok_stream" in audit
print("cloud-llm: local/cloud switching, egress guard and audit OK")
PY
PY_PID=$!
PIDS+=($PY_PID)
sleep 2

HARNESSOS_LLMGW_CONFIG="$TMP/config.json" HARNESSOS_LLM_KEY_DIR="$TMP/keys" HARNESSOS_AUDIT_LOG="$TMP/audit.jsonl" \
"$BIN" >"$TMP/llmgw.log" 2>&1 &
PIDS+=($!)
sleep 2

# The embedded Python process drives the assertions, then exits.
wait "$PY_PID"
kill "${PIDS[1]}" 2>/dev/null || true
echo "cloud-llm: PASS"
