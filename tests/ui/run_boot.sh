#!/usr/bin/env bash
# Deterministic gate for the HarnessOS first boot screen.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
mkdir -p tests/ui/screenshots
python3 tests/ui/mock_server.py --port 18151 --html crates/harnessui/web/index.html \
  --boot-ready-after 3 >/tmp/harnessui-boot-mock.log 2>&1 &
mock=$!
trap 'kill "$mock" 2>/dev/null || true' EXIT
sleep 1
node tests/ui/boot_check.js http://127.0.0.1:18151/?lang=ru
