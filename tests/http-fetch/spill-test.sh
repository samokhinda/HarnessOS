#!/usr/bin/env bash
# Verify that http.fetch no longer truncates at 64 KiB and that toold keeps the
# full bounded tool result in its spill file for the model's read/grep tools.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"

TOOLD="./target/release/toold"
HARNESSCTL="./target/release/harnessctl"
TOOL="tools/http-fetch/target/release/http-fetch"
[ -x "$TOOLD" ] || { echo "http-spill: build harness binaries first"; exit 1; }
[ -x "$HARNESSCTL" ] || { echo "http-spill: harnessctl missing"; exit 1; }
[ -x "$TOOL" ] || cargo build --release --manifest-path tools/http-fetch/Cargo.toml >/dev/null

PORT="${HTTP_SPILL_PORT:-18774}"
TMP="$(mktemp -d)"
TPID=""
SPID=""
SPILL_PATH=""
cleanup() {
    [ -n "$TPID" ] && kill "$TPID" 2>/dev/null || true
    [ -n "$SPID" ] && kill "$SPID" 2>/dev/null || true
    [ -n "$SPILL_PATH" ] && rm -f "$SPILL_PATH" 2>/dev/null || true
    rm -rf "$TMP"
}
trap cleanup EXIT

mkdir -p "$TMP/www" "$TMP/tools/http.fetch" "$TMP/user"
python3 -c 'open("'"$TMP"'/www/big.txt", "wb").write(b"X" * 80000)'
python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$TMP/www" >"$TMP/http.log" 2>&1 &
SPID=$!
sleep 1

cp "$TOOL" "$TMP/tools/http.fetch/http-fetch"
cp tools/http-fetch/tool.toml "$TMP/tools/http.fetch/tool.toml"
sed "s|^allow_net = .*|allow_net = [\"127.0.0.1:$PORT\"]|" harness.toml > "$TMP/harness.toml"
export HARNESSOS_CONFIG="$TMP/harness.toml"
export HARNESSOS_TOOLS_SYSTEM_DIR="$TMP/tools"
export HARNESSOS_TOOLS_USER_DIR="$TMP/user"
export HARNESSOS_TOOLD_SOCKET="$TMP/tools.sock"
export TOOLD_ALLOW_UNSANDBOXED=1
"$TOOLD" >"$TMP/toold.log" 2>&1 &
TPID=$!
sleep 1

OUT="$(mktemp)"
"$HARNESSCTL" tool-call http.fetch "{\"url\":\"http://127.0.0.1:$PORT/big.txt\"}" > "$OUT"
python3 - "$OUT" <<'PY'
import json, re, sys
payload = json.load(open(sys.argv[1]))
text = payload["content"][0]["text"]
assert "X" * 80000 in text, f"body was truncated before spill ({len(text)} chars)"
match = re.search(r"\[full output: (/\S+) \((\d+) bytes\)\]", text)
assert match, text[-1000:]
path, size = match.group(1), int(match.group(2))
assert size >= 80000, (path, size)
saved = open(path, encoding="utf-8", errors="replace").read()
assert "X" * 80000 in saved, "spill file lost the large body"
print(path)
PY
SPILL_PATH="$(python3 - "$OUT" <<'PY'
import json, re, sys
text = json.load(open(sys.argv[1]))["content"][0]["text"]
print(re.search(r"\[full output: (/\S+) ", text).group(1))
PY
)"
echo "http-spill: PASS"
