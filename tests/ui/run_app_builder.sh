#!/usr/bin/env bash
# Deterministic gate for the visual application builder in app-manager.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
python3 tests/ui/mock_server.py --port 18160 \
  --html crates/harnessui/web/index.html --demo-sessions --demo-apps \
  >/tmp/harnessui-builder-mock.log 2>&1 &
mock=$!
trap 'kill "$mock" 2>/dev/null || true' EXIT
sleep 1
node tests/ui/app_builder_check.js http://127.0.0.1:18160/?lang=ru
