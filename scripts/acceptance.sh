#!/usr/bin/env bash
# Full acceptance run on a clean checkout (Linux or the Docker build image).
#
#   ./scripts/acceptance.sh
#
# Builds everything from scratch (kernel, llama.cpp at the pinned commit, model,
# rootfs, GPT disk), then exercises UEFI A/B boot, automatic rollback, SBOM and
# the release bundle.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

log() { printf '\n=== acceptance: %s ===\n' "$*"; }

log "build kernel + llama.cpp + model + rootfs + image"
make _build

log "build A/B slots + state + UEFI GPT disk"
./image/build/build-slots.sh

log "smoke slot A (UEFI/GRUB)"
SLOT=a SMOKE_RETRIES=2 ./image/build/smoke.sh

log "smoke slot B (switch grubenv default, then boot)"
./image/build/disk-env.sh set default=1 >/dev/null
SLOT=b SMOKE_RETRIES=2 ./image/build/smoke.sh
./image/build/disk-env.sh set default=0 boot_attempts=0 boot_success=0 >/dev/null

log "automatic rollback tests (health commit, 2 failures, power loss, broken slot)"
./tests/ab/rollback.py

log "http.fetch TLS policy gate"
./tests/http-fetch/tls-test.sh

log "SSH remote management gate"
./tests/remote/test.py

log "LLM gateway local/cloud gate"
./tests/cloud-llm/test.sh

log "GBNF grammar gate (valid ReAct JSON)"
./tests/grammar/test.sh

log "SBOM + checksums"
./image/build/sbom.sh

log "release bundle"
./image/build/make-release.sh

log "verify release bundle"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
# Pick the newest bundle: dist may also contain older releases.
TARBALL="$(ls -t dist/harnessos-*.tar.gz | head -n 1)"
tar -xzf "$TARBALL" -C "$TMP"
( cd "$TMP"/harnessos-* && ./verify.sh )

log "ACCEPTANCE PASSED"
