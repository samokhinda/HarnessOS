#!/usr/bin/env bash
# Build a data-only ISO with the local GGUF models from models.img.
#
# Used by the installer's "GGUF with USB/CD" flow: the ISO contains the
# current bundled Qwen3 model (and any additional models in the model layer)
# plus SHA256SUMS/manifest.json. It is independent of the target architecture.
#
# Env: MODEL_IMG (default image/out/models.img), ISO_PATH (default
# image/out/harnessos-model.iso).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
require_linux
for tool in debugfs xorriso sha256sum; do need_cmd "$tool"; done

MODEL_IMG="${MODEL_IMG:-$OUT_DIR/models.img}"
ISO="${ISO_PATH:-$OUT_DIR/harnessos-model.iso}"
STAGE="$OUT_DIR/model-iso-stage"

[ -f "$MODEL_IMG" ] || die "missing $MODEL_IMG (run make model)"

rm -rf "$STAGE"
mkdir -p "$STAGE"
debugfs -R "cat /manifest.json" "$MODEL_IMG" > "$STAGE/manifest.json" 2>/dev/null \
    || die "cannot read manifest.json from $MODEL_IMG"

# Extract every model listed in the model layer manifest. `debugfs dump`
# preserves file names; paths in manifest.json are relative to /.
python3 - "$STAGE/manifest.json" > "$STAGE/files.txt" <<'PY'
import json, sys
manifest = json.load(open(sys.argv[1]))
for item in manifest.get("models", []):
    print(item["file"])
PY
while IFS= read -r file; do
    [ -n "$file" ] || continue
    debugfs -R "dump /$file $STAGE/$file" "$MODEL_IMG" >/dev/null 2>&1 \
        || die "cannot extract /$file from $MODEL_IMG"
done < "$STAGE/files.txt"
rm -f "$STAGE/files.txt"

(cd "$STAGE" && sha256sum *.gguf > SHA256SUMS)
cat > "$STAGE/README.txt" <<'TXT'
HarnessOS offline model media (data ISO).

Use with the HarnessOS installer: boot the installer ISO with this disc as a
second CD/DVD (or copy the .gguf files to a USB drive), then choose
"GGUF with USB/CD" and select the model.

The current bundled local model is Qwen3-0.6B Q4_K_M. Additional third-party
GGUF models can be installed the same way; the installer verifies SHA256SUMS.
TXT

mkdir -p "$(dirname "$ISO")"
rm -f "$ISO"
xorriso -as mkisofs -iso-level 3 -J -joliet-long -r -V HARNESSOS-MODEL \
    -o "$ISO" "$STAGE" >/dev/null 2>&1 || die "xorriso failed"
log "model iso: $ISO ($(du -h "$ISO" | cut -f1))"
