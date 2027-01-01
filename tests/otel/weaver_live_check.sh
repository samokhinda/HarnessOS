#!/usr/bin/env bash
# Non-blocking GenAI semconv live-check via Weaver.
#
# This gate reports findings but never fails the build: it pins Weaver 0.28.0
# (the version contemporary with semconv-genai v0.1.0) and runs
# `weaver registry live-check --fail-on none` against the sample spans in
# `tests/otel/fixtures/sample_spans.json`.
#
#   ./tests/otel/weaver_live_check.sh
#
# Weaver and the v0.1.0 registry are cached under `build/tools/` (gitignored)
# and downloaded/cloned on first use.
set -uo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
TOOLS="$REPO/build/tools"
WEAVER_VERSION="0.28.0"
GENAI_REF="v0.1.0"

log() { printf '=== weaver: %s ===\n' "$*" >&2; }

host_asset() {
  local os arch
  os="$(uname -s)"
  arch="$(uname -m)"
  case "$os/$arch" in
    Darwin/arm64) echo "aarch64-apple-darwin" ;;
    Darwin/x86_64) echo "x86_64-apple-darwin" ;;
    Linux/x86_64) echo "x86_64-unknown-linux-gnu" ;;
    Linux/aarch64) echo "aarch64-unknown-linux-gnu" ;;
    *) echo "" ;;
  esac
}

resolve_weaver() {
  local asset bin url
  asset="$(host_asset)"
  bin="$TOOLS/weaver-$WEAVER_VERSION/weaver"
  if [ -x "$bin" ]; then
    echo "$bin"
    return 0
  fi
  if [ -z "$asset" ]; then
    log "unsupported host for prebuilt Weaver; skipping"
    return 1
  fi
  url="https://github.com/open-telemetry/weaver/releases/download/v$WEAVER_VERSION/weaver-$asset.tar.xz"
  log "downloading Weaver $WEAVER_VERSION ($asset)"
  mkdir -p "$TOOLS/weaver-$WEAVER_VERSION"
  if ! curl -fsSL "$url" | tar -xJ -C "$TOOLS/weaver-$WEAVER_VERSION"; then
    log "failed to download/extract Weaver; skipping"
    return 1
  fi
  bin="$(find "$TOOLS/weaver-$WEAVER_VERSION" -type f -name weaver -perm -u+x -print -quit)"
  if [ -n "$bin" ] && [ -x "$bin" ]; then
    echo "$bin"
  else
    log "weaver binary not found after extraction; skipping"
    return 1
  fi
}

resolve_registry() {
  local dir="$TOOLS/semconv-genai-$GENAI_REF"
  if [ -f "$dir/model/manifest.yaml" ]; then
    echo "$dir/model"
    return 0
  fi
  rm -rf "$dir"
  log "cloning semconv-genai $GENAI_REF"
  if ! git clone --depth 1 --branch "$GENAI_REF" \
    https://github.com/open-telemetry/semantic-conventions-genai.git "$dir" >/dev/null 2>&1; then
    log "failed to clone registry; skipping"
    return 1
  fi
  if [ -f "$dir/model/manifest.yaml" ]; then
    echo "$dir/model"
  else
    log "registry manifest not found; skipping"
    return 1
  fi
}

WORK=""

main() {
  local weaver registry
  weaver="$(resolve_weaver)" || return 0
  registry="$(resolve_registry)" || return 0

  WORK="$(mktemp -d)"
  trap 'rm -rf "$WORK"' EXIT

  python3 - "$WORK" <<'PY'
import json, sys
work = sys.argv[1]
spans = json.load(open("tests/otel/fixtures/sample_spans.json"))
# Baseline-only subset: drop custom harness.* and main-only [M] attributes so
# the report reflects the v0.1.0 contract rather than our extensions.
drop = {
    "harness.agent.id", "harness.session", "harness.step", "harness.tool.name",
    "harness.tool.call_id", "harness.tool.args_hash", "harness.tool.ok",
    "gen_ai.agent.invocation.root", "gen_ai.response.cached",
}
samples = [{
    "resource": {"attributes": [
        {"name": "service.name", "value": "harnessos"},
        {"name": "gen_ai.main_agent.id", "value": "a-assistant"},
        {"name": "gen_ai.main_agent.name", "value": "assistant"},
    ]}
}]
for span in spans:
    attrs = [{"name": k, "value": v} for k, v in span["attributes"].items() if k not in drop]
    samples.append({"span": {
        "name": span["name"],
        "kind": (span.get("kind") or "INTERNAL").lower(),
        "status": {"code": (span.get("status", {}).get("code") or "UNSET").lower(), "message": ""},
        "attributes": attrs,
    }})
json.dump(samples, open(f"{work}/sample.json", "w"), indent=1)
open(f"{work}/weaver.toml", "w").write('''[["live-check".matchers]]
id = "harnessos.invoke-agent"
sample_type = "span"
when = 'name.startsWith("invoke_agent")'
signal = "gen_ai.invoke_agent.internal"

[["live-check".matchers]]
id = "harnessos.inference"
sample_type = "span"
when = 'name.startsWith("chat ")'
signal = "gen_ai.client.inference"

[["live-check".matchers]]
id = "harnessos.execute-tool"
sample_type = "span"
when = 'name.startsWith("execute_tool ")'
signal = "gen_ai.execute_tool"
''')
PY

  log "running live-check (non-blocking)"
  "$weaver" registry live-check \
    --registry "$registry" \
    --input-source "$WORK/sample.json" \
    --input-format json \
    --config "$WORK/weaver.toml" \
    --format json \
    --fail-on none \
    --v2 || true
}

main
