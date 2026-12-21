#!/usr/bin/env bash
# Reproduce P1 UI screenshots + axe checks against a deterministic mock.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
mkdir -p tests/ui/screenshots
cargo run -q -p harnessos-harnessui -- --print-html > tests/ui/index.html
python3 tests/ui/mock_server.py --port 18091 >/tmp/harnessui-p1-mock.log 2>&1 &
mock=$!
trap 'kill "$mock" 2>/dev/null || true' EXIT
sleep 1
node tests/ui/p1_check.js http://127.0.0.1:18091/
