#!/usr/bin/env bash
# Guard: the OS image must not ship vendor-specific model profiles.
#
# Protocols (local/openai/anthropic/gemini) are code; profiles are user data.
# `deepseek` is the only retained test default and may appear only in the base
# config and the beta state provisioning script.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

fail=0

# Scanned surface: gateway config, rootfs, agent manifests, installer state
# provisioning. Model ISO recipes (image/build/build-model.sh) describe local
# GGUF files and are intentionally out of scope.
scan_paths=(image/llmgw image/rootfs image/agents image/llm image/build/build-state.sh image/build/build-rootfs.sh)

if hits=$(grep -RInE 'qwen|moonshot|kimi|zai|openai\.com|gpt-4o' "${scan_paths[@]}" \
    --include='*.json' --include='*.sh' 2>/dev/null); then
    echo "no-vendor-profiles: vendor entries found in image:" >&2
    echo "$hits" >&2
    fail=1
fi

if hits=$(grep -RIn 'deepseek' "${scan_paths[@]}" \
    --include='*.json' --include='*.sh' 2>/dev/null \
    | grep -v '^image/llmgw/default.json:' \
    | grep -v '^image/build/build-state.sh:'); then
    echo "no-vendor-profiles: 'deepseek' outside the test default:" >&2
    echo "$hits" >&2
    fail=1
fi

if [ "$fail" -ne 0 ]; then
    exit 1
fi
echo "no-vendor-profiles: PASS (image ships protocols + local/deepseek only)"
