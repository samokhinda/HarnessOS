#!/usr/bin/env bash
# Build a LUKS2-encrypted state image. Requires a privileged container
# (/dev/mapper/control) and cryptsetup.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
require_linux
for tool in cryptsetup mkfs.ext4 truncate openssl; do need_cmd "$tool"; done
[ -e /dev/mapper/control ] || die "encrypted state build needs /dev/mapper/control (run --privileged)"
OUT="$OUT_DIR"
STAGE="$OUT/state-stage"
[ -d "$STAGE" ] || "$REPO_ROOT/image/build/build-state.sh"
KEY="${STATE_KEY_FILE:-$OUT/state.luks.key}"
LUKS="$OUT/state.luks"
mkdir -p "$OUT"
if [ ! -f "$KEY" ]; then
    umask 077
    openssl rand 64 > "$KEY" 2>/dev/null || head -c 64 /dev/urandom > "$KEY"
    chmod 600 "$KEY"
    log "state key: $KEY (keep separate from the disk!)"
fi
rm -f "$LUKS"
truncate -s 128M "$LUKS"
cryptsetup luksFormat --type luks2 --batch-mode --key-file "$KEY" \
    --cipher aes-xts-plain64 --key-size 512 "$LUKS" >/dev/null
cryptsetup open --key-file "$KEY" "$LUKS" harness-state-build >/dev/null
mkfs.ext4 -q -F -L harnessos-state-enc -d "$STAGE" /dev/mapper/harness-state-build
cryptsetup close harness-state-build >/dev/null
log "encrypted state: $LUKS"
