#!/usr/bin/env bash
# Run the ARM64 agent gate subset on the host (HVF/KVM).
#
# Covers sandbox/uid/cgroup/Landlock, audit, security controls, file tools,
# agent lifecycle, model switching, session resume and SSH. Two groups are
# excluded from the ARM64 batch:
#   * approval_grants and chat-driven checks are model-dependent: the local
#     Qwen3-0.6B wraps tool calls into {"answer": "..."} instead of calling the
#     tool; the approval engine itself is covered by tool_pipeline unit tests
#     and by the x86 suite with a stronger model;
#   * OTA gates need persistent OVMF NVRAM; HarnessBoot/UEFI rollback is covered
#     by `arm64-rollback-test`.
set -uo pipefail
REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO"

gates=(
    tests/agent/sandbox.py
    tests/agent/audit.py
    tests/agent/security.py
    tests/agent/fs_tools.py
    tests/agent/agent_cli.py
    tests/agent/model_switch.py
    tests/agent/session_resume.py
    tests/agent/storage.py
    tests/agent/checkpoint.py
    tests/agent/services.py
    tests/agent/mcp.py
    tests/agent/mcp_grants.py
    tests/agent/tool_scopes.py
    tests/agent/network_tools.py
    tests/agent/packages.py
    tests/agent/schedule.py
    tests/remote/test.py
    tests/release/ui_api.py
    tests/release/network_api.py
    tests/release/skills_api.py
)

mkdir -p build/arm64-gates
failed=()
for gate in "${gates[@]}"; do
    name="$(basename "$gate" .py)"
    log="build/arm64-gates/$name.log"
    printf '== %s\n' "$name"
    if timeout 480 "$REPO/tests/arm64/run_gate.sh" "$gate" >"$log" 2>&1; then
        printf 'PASS %s (%s)\n' "$name" "$log"
    else
        printf 'FAIL %s (%s)\n' "$name" "$log"
        tail -n 15 "$log" >&2
        failed+=("$name")
    fi
done

if [ "${#failed[@]}" -gt 0 ]; then
    printf 'arm64 gates FAILED: %s\n' "${failed[*]}" >&2
    exit 1
fi
printf 'arm64 gates PASS: %s\n' "${gates[*]##*/}"
