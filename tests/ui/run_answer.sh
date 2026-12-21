#!/usr/bin/env bash
# ask_user answer-card UI check: options + free text go through /api/answer.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
mkdir -p tests/ui/screenshots
cargo run -q -p harnessos-harnessui -- --print-html > tests/ui/index.html
python3 tests/ui/mock_server.py --port 18124 >/tmp/harnessui-answer-mock.log 2>&1 &
mock=$!
trap 'kill "$mock" 2>/dev/null || true' EXIT
sleep 1
node tests/ui/answer_check.js
