#!/usr/bin/env bash
# Interactive UI check against a deterministic AG-UI mock.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
mkdir -p tests/ui/screenshots
cargo run -q -p harnessos-harnessui -- --print-html > tests/ui/index.html
python3 tests/ui/mock_server.py --port 18094 >/tmp/harnessui-chat-mock.log 2>&1 &
mock=$!
trap 'kill "$mock" 2>/dev/null || true' EXIT
sleep 1
node tests/ui/chat_check.js
