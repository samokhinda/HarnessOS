#!/usr/bin/env bash
# A2UI action approval card and pending API.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
mkdir -p tests/ui/screenshots
python3 tests/ui/mock_server.py --port 18153 \
  --html crates/harnessui/web/index.html --demo-sessions --demo-apps \
  >/tmp/harnessui-ui-approval-mock.log 2>&1 &
mock=$!
trap 'kill "$mock" 2>/dev/null || true' EXIT
sleep 1
node tests/ui/ui_approval_check.js http://127.0.0.1:18153/?lang=ru
