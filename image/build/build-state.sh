#!/usr/bin/env bash
# Build the shared state layer: /var/lib/harness (sessions, audit, user tools)
# that survives A/B slot switches. Exposed to the guest as the third virtio disk
# (/dev/vdc) and mounted by pid1.
#
# Env: FORCE=1 rebuild, STATE_SIZE (default 64M)
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

require_linux
need_cmd mkfs.ext4

IMG="$OUT_DIR/state.img"
SIZE="${STATE_SIZE:-64M}"
STAGE="$OUT_DIR/state-stage"

if [ -f "$IMG" ] && [ "${FORCE:-0}" != "1" ]; then
    log "state layer exists: $IMG (FORCE=1 to rebuild)"
    exit 0
fi

rm -rf "$STAGE"
mkdir -p "$STAGE/tools" "$STAGE/packages"
cat > "$STAGE/README" <<'EOS'
HarnessOS shared state layer: sessions.db, audit.jsonl, user tools.
Mounted by pid1 at /var/lib/harness and shared between A/B slots.
Sign `.oci` packages placed in `/var/lib/harness/packages` from the UI
(Catalog card) or `harnessctl agent install <path>`.
EOS

# Beta cloud profile: the key is supplied outside git (or via DEEPSEEK_KEY_FILE).
# Never print the key. The beta image is expected to be cleaned before production.
BETA_KEY="${DEEPSEEK_KEY_FILE:-$REPO_ROOT/image/llm/beta-deepseek.key}"
if [ -f "$BETA_KEY" ]; then
    mkdir -p "$STAGE/llm"
    install -m 0600 "$BETA_KEY" "$STAGE/llm/deepseek.key"
    # Agents follow the OS default model (`llm-active`) unless they carry a
    # personal setting in `agent-model/<id>`.
    printf 'deepseek\n' > "$STAGE/llm-active"
    log "beta cloud profile: deepseek active (key provisioned, not logged)"
fi

# Explicit default profile (ARM64 test images pin `local` so the gates never
# depend on the beta cloud key or network availability).
if [ -n "${LLM_ACTIVE:-}" ]; then
    printf '%s\n' "$LLM_ACTIVE" > "$STAGE/llm-active"
    log "default LLM profile: $LLM_ACTIVE"
fi

rm -f "$IMG"
truncate -s "$SIZE" "$IMG"
mkfs.ext4 -q -F -L harnessos-state -d "$STAGE" "$IMG"
log "state layer: $IMG ($SIZE)"
