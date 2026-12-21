#!/usr/bin/env bash
# Deterministic gate for the desktop main screen, taskbar and agent windows.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
mkdir -p tests/ui/screenshots
python3 tests/ui/mock_server.py --port 18150 \
  --html crates/harnessui/web/index.html --demo-sessions --demo-apps \
  >/tmp/harnessui-desktop-mock.log 2>&1 &
mock=$!
trap 'kill "$mock" 2>/dev/null || true' EXIT
sleep 1
node tests/ui/desktop_check.js http://127.0.0.1:18150/?lang=ru
