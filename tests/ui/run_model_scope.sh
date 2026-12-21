#!/usr/bin/env bash
# Deterministic gate for agent-default vs session model ownership.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
mkdir -p tests/ui/screenshots
python3 tests/ui/mock_server.py --port 18161 \
  --html crates/harnessui/web/index.html \
  >/tmp/harnessui-model-scope-mock.log 2>&1 &
mock=$!
trap 'kill "$mock" 2>/dev/null || true' EXIT
sleep 1
node tests/ui/model_scope_check.js http://127.0.0.1:18161/?lang=ru
