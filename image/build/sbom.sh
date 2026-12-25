#!/usr/bin/env bash
# Generate a minimal SBOM and SHA256SUMS for the image artifacts.
#
# Env: HARNESSOS_SIGNING_KEY (optional openssl private key to sign SHA256SUMS)
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

require_linux
need_cmd python3
need_cmd sha256sum

HARNESSOS_VERSION="$(versions_get harnessos_version || echo unknown)"
KERNEL_VERSION="$(versions_get kernel_version || echo unknown)"
KERNEL_SHA256="$(versions_get kernel_sha256 || true)"
LLAMA_CPP_REF="$(versions_get llama_cpp_ref || echo unknown)"
LLAMA_CPP_DESCRIBE="$(versions_get llama_cpp_describe || true)"
MODEL_NAME="$(versions_get model_name || echo unknown)"
MODEL_SHA256="$(versions_get model_sha256 || true)"

if [ -f "$OUT_DIR/harnessos.img" ] && command -v mcopy >/dev/null 2>&1; then
    TMP_ESP="$(mktemp)"
    dd if="$OUT_DIR/harnessos.img" of="$TMP_ESP" bs=1M skip=1 count=64 status=none
    mdel -i "$TMP_ESP" ::/SMOKE 2>/dev/null || true
    dd if="$TMP_ESP" of="$OUT_DIR/harnessos.img" bs=1M seek=1 conv=notrunc status=none
    rm -f "$TMP_ESP"
fi

KERNEL_SHA256="$KERNEL_SHA256" LLAMA_CPP_DESCRIBE="$LLAMA_CPP_DESCRIBE" \
HARNESSOS_VERSION="$HARNESSOS_VERSION" \
python3 - "$OUT_DIR" "$KERNEL_VERSION" "$LLAMA_CPP_REF" "$MODEL_NAME" "$MODEL_SHA256" > "$OUT_DIR/sbom.json" <<'PY'
import hashlib
import json
import os
import sys

out, kernel, llama, model, model_sha = sys.argv[1:6]


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


packages = []
artifacts = [
    "bzImage",
    "models.img",
    "state.img",
    "harnessos.img",
    "harnessos-a.img",
    "harnessos-b.img",
    "llama/llama-server",
]
for name in artifacts:
    path = os.path.join(out, name)
    if os.path.isfile(path):
        packages.append(
            {
                "name": name,
                "type": "artifact",
                "size": os.path.getsize(path),
                "sha256": sha256(path),
            }
        )

trust_entries = {}
for root_name in ("rootfs-a", "rootfs"):
    trust_root = os.path.join(out, root_name, "etc/harness/trust")
    if not os.path.isdir(trust_root):
        continue
    for entry in sorted(os.listdir(trust_root)):
        path = os.path.join(trust_root, entry)
        if os.path.isfile(path):
            trust_entries[f"etc/harness/trust/{entry}"] = {
                "name": f"etc/harness/trust/{entry}",
                "type": "trust",
                "size": os.path.getsize(path),
                "sha256": sha256(path),
            }
    if trust_entries:
        break
packages.extend(trust_entries[name] for name in sorted(trust_entries))
for root_name in ("rootfs-a", "rootfs"):
    tools_root = os.path.join(out, root_name, "usr/lib/harness/tools")
    if not os.path.isdir(tools_root):
        continue
    tool_entries = []
    for tool in sorted(os.listdir(tools_root)):
        tool_dir = os.path.join(tools_root, tool)
        if not os.path.isdir(tool_dir):
            continue
        for entry in sorted(os.listdir(tool_dir)):
            path = os.path.join(tool_dir, entry)
            if os.path.isfile(path):
                tool_entries.append(
                    {
                        "name": f"{tool}/{entry}",
                        "type": "tool",
                        "size": os.path.getsize(path),
                        "sha256": sha256(path),
                    }
                )
    if tool_entries:
        packages.extend(tool_entries)
        break

document = {
    "schema": "harnessos-sbom/1",
    "harnessos_version": os.environ.get("HARNESSOS_VERSION", "unknown"),
    "generated_at": int(os.environ.get("SOURCE_DATE_EPOCH", "0")),
    "pinned": {
        "kernel": kernel,
        "kernel_sha256": os.environ.get("KERNEL_SHA256", ""),
        "llama_cpp_ref": llama,
        "llama_cpp_describe": os.environ.get("LLAMA_CPP_DESCRIBE", ""),
        "model": model,
        "model_sha256": model_sha,
    },
    "slots": ["a", "b"],
    "packages": packages,
}
json.dump(document, sys.stdout, indent=2, sort_keys=True)
sys.stdout.write("\n")
PY

(
    cd "$OUT_DIR"
    sha256sum bzImage models.img state.img harnessos-a.img harnessos-b.img sbom.json \
        > SHA256SUMS
)

if [ -n "${HARNESSOS_SIGNING_KEY:-}" ] && command -v openssl >/dev/null 2>&1; then
    openssl dgst -sha256 -sign "$HARNESSOS_SIGNING_KEY" \
        -out "$OUT_DIR/SHA256SUMS.sig" "$OUT_DIR/SHA256SUMS"
    log "signed: $OUT_DIR/SHA256SUMS.sig"
fi

log "sbom: $OUT_DIR/sbom.json ($(python3 -c 'import json,sys;print(len(json.load(open(sys.argv[1]))["packages"]))' "$OUT_DIR/sbom.json") packages)"
log "checksums: $OUT_DIR/SHA256SUMS"
