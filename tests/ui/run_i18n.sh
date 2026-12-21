#!/usr/bin/env bash
# Deterministic UI gate for the agent wizard polish and ru/en i18n.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
mkdir -p tests/ui/screenshots
python3 tests/ui/mock_server.py --port 18091 \
  --html crates/harnessui/web/index.html --demo-sessions \
  >/tmp/harnessui-i18n-mock.log 2>&1 &
mock=$!
trap 'kill "$mock" 2>/dev/null || true' EXIT
sleep 1
node tests/ui/i18n_check.js http://127.0.0.1:18091/
