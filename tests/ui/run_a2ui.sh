#!/usr/bin/env bash
# Deterministic gate for the A2UI renderer, UI actions and MCP Apps host.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
mkdir -p tests/ui/screenshots
python3 tests/ui/mock_server.py --port 18094 \
  --html crates/harnessui/web/index.html --demo-apps \
  >/tmp/harnessui-a2ui-mock.log 2>&1 &
mock=$!
trap 'kill "$mock" 2>/dev/null || true' EXIT
sleep 1
node tests/ui/a2ui_check.js http://127.0.0.1:18094/
