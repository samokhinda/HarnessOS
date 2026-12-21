#!/usr/bin/env bash
# Run an existing QEMU gate against the ARM64 image on the host (HVF/KVM).
#
# Usage: tests/arm64/run_gate.sh tests/agent/sandbox.py
set -euo pipefail
REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
GATE="${1:?usage: run_gate.sh <tests/... gate.py>}"
[ -f "$REPO/$GATE" ] || { echo "arm64 gate: missing $GATE" >&2; exit 1; }

export HARNESSOS_ARCH=arm64
export OUT_DIR="${OUT_DIR:-$REPO/image/out-arm64}"
export HARNESSOS_TEST_DISK="${HARNESSOS_TEST_DISK:-$REPO/image/out-arm64/harnessos.img}"
export HARNESSOS_TEST_MODEL="${HARNESSOS_TEST_MODEL:-$REPO/image/out-arm64/models.img}"
exec python3 "$REPO/$GATE"
