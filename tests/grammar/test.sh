#!/usr/bin/env bash
# GBNF grammar integration test: llama-server must return valid ReAct JSON.
#
# Starts the local llama-server with the repo model, sends prompts constrained
# by image/grammar/agent.gbnf and asserts the output parses as JSON with either
# an "answer" or a "tool" key.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"

LLAMA="image/out/llama/llama-server"
[ -x "$LLAMA" ] || { echo "grammar: build llama first (make llama)"; exit 1; }
MODEL="$(ls build/cache/models/*.gguf 2>/dev/null | head -n 1 || true)"
[ -n "$MODEL" ] || { echo "grammar: model cache missing (make model)"; exit 1; }

PORT="${GRAMMAR_PORT:-18091}"
LOG="$(mktemp)"
"$LLAMA" -m "$MODEL" --host 127.0.0.1 --port "$PORT" -c 2048 -t 2 >"$LOG" 2>&1 &
PID=$!
cleanup() { kill "$PID" 2>/dev/null || true; rm -f "$LOG"; }
trap cleanup EXIT

python3 - "$PORT" "$REPO_ROOT/image/grammar/agent.gbnf" <<'PY'
import json
import sys
import time
import urllib.request

port = int(sys.argv[1])
grammar = open(sys.argv[2]).read()
base = f"http://127.0.0.1:{port}"

for _ in range(120):
    try:
        urllib.request.urlopen(base + "/health", timeout=2)
        break
    except Exception:
        time.sleep(1)
else:
    print("grammar: llama-server did not become healthy", file=sys.stderr)
    sys.exit(1)

prompts = [
    "What is 2+2? Reply with a JSON answer object.",
    "Use the calc tool to compute 17*23. Reply with a JSON tool call.",
    "What is the capital of France? Reply with a JSON answer object.",
]
for prompt in prompts:
    body = json.dumps({
        "model": "test",
        "messages": [{"role": "user", "content": prompt}],
        "max_tokens": 128,
        "temperature": 0,
        "grammar": grammar,
    }).encode()
    request = urllib.request.Request(
        base + "/v1/chat/completions",
        data=body,
        headers={"Content-Type": "application/json"},
    )
    data = json.loads(urllib.request.urlopen(request, timeout=180).read())
    content = data["choices"][0]["message"]["content"]
    try:
        value = json.loads(content)
    except Exception as error:
        print(f"grammar: invalid JSON for {prompt!r}: {content!r}: {error}", file=sys.stderr)
        sys.exit(1)
    if not any(key in value for key in ("answer", "tool")):
        print(f"grammar: missing answer/tool key for {prompt!r}: {value!r}", file=sys.stderr)
        sys.exit(1)
    print(f"grammar: OK {list(value)[:3]} <- {prompt[:40]!r}")

print("grammar: PASS")
PY
