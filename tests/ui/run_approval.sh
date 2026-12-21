#!/usr/bin/env bash
# Approval-card UI check: button under warning, decision call, success state.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
mkdir -p tests/ui/screenshots
cargo run -q -p harnessos-harnessui -- --print-html > tests/ui/index.html
python3 tests/ui/mock_server.py --port 18096 >/tmp/harnessui-approval-mock.log 2>&1 &
mock=$!
trap 'kill "$mock" 2>/dev/null || true' EXIT
sleep 1
node tests/ui/approval_check.js
node tests/ui/repeat_approval_check.js
