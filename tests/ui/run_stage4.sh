#!/usr/bin/env bash
# Stage 4 UI gate against the deterministic mock server (with token login).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
mkdir -p tests/ui/screenshots
cargo run -q -p harnessos-harnessui -- --print-html > tests/ui/index.html
python3 tests/ui/mock_server.py --port 18095 --auth-token demo-token >/tmp/harnessui-stage4-mock.log 2>&1 &
mock=$!
trap 'kill "$mock" 2>/dev/null || true' EXIT
sleep 1
node tests/ui/stage4_check.js http://127.0.0.1:18095/
