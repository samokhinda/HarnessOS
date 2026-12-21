#!/usr/bin/env bash
# A2UI widget_messages surfaces in the window and right dock.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
mkdir -p tests/ui/screenshots
python3 tests/ui/mock_server.py --port 18152 \
  --html crates/harnessui/web/index.html --demo-sessions --demo-apps \
  >/tmp/harnessui-widget-mock.log 2>&1 &
mock=$!
trap 'kill "$mock" 2>/dev/null || true' EXIT
sleep 1
node tests/ui/widget_check.js http://127.0.0.1:18152/?lang=ru
