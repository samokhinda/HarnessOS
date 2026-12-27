#!/usr/bin/env bash
# ARM64 SBOM + checksums for release artifacts (beta channel).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

require_linux
need_cmd python3
need_cmd sha256sum

OUT="$OUT_ARM"
VERSION="$(versions_get harnessos_version || echo unknown)"
KERNEL_VERSION="$(versions_get kernel_version || echo unknown)"
KERNEL_SHA256="$(versions_get kernel_sha256 || true)"
LLAMA_REF="$(versions_get llama_cpp_ref || echo unknown)"
LLAMA_DESCRIBE="$(versions_get llama_cpp_describe || true)"
MODEL_NAME="$(versions_get model_name || echo unknown)"
MODEL_SHA256="$(versions_get model_sha256 || true)"

if [ -f "$OUT/harnessos.img" ] && command -v mcopy >/dev/null 2>&1; then
    TMP_ESP="$(mktemp)"
    dd if="$OUT/harnessos.img" of="$TMP_ESP" bs=1M skip=1 count=64 status=none
    mdel -i "$TMP_ESP" ::/SMOKE 2>/dev/null || true
    dd if="$TMP_ESP" of="$OUT/harnessos.img" bs=1M seek=1 conv=notrunc status=none
    rm -f "$TMP_ESP"
fi

KERNEL_SHA256="$KERNEL_SHA256" LLAMA_DESCRIBE="$LLAMA_DESCRIBE" \
HARNESSOS_VERSION="$VERSION" python3 - "$OUT" "$KERNEL_VERSION" "$LLAMA_REF" \
    "$MODEL_NAME" "$MODEL_SHA256" > "$OUT/sbom.json" <<'PY'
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
for name in (
    "Image",
    "models.img",
    "state.img",
    "harnessos.img",
    "harnessos-a.img",
    "harnessos-b.img",
    "installer-arm64.iso",
    "installer-arm64.img",
    "llama/llama-server",
):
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

trust_root = os.path.join(out, "rootfs-a", "etc/harness/trust")
if os.path.isdir(trust_root):
    for entry in sorted(os.listdir(trust_root)):
        path = os.path.join(trust_root, entry)
        if os.path.isfile(path):
            packages.append(
                {
                    "name": f"etc/harness/trust/{entry}",
                    "type": "trust",
                    "size": os.path.getsize(path),
                    "sha256": sha256(path),
                }
            )

tools_root = os.path.join(out, "rootfs-a", "usr/lib/harness/tools")
if os.path.isdir(tools_root):
    for tool in sorted(os.listdir(tools_root)):
        tool_dir = os.path.join(tools_root, tool)
        if not os.path.isdir(tool_dir):
            continue
        for entry in sorted(os.listdir(tool_dir)):
            path = os.path.join(tool_dir, entry)
            if os.path.isfile(path):
                packages.append(
                    {
                        "name": f"{tool}/{entry}",
                        "type": "tool",
                        "size": os.path.getsize(path),
                        "sha256": sha256(path),
                    }
                )

document = {
    "schema": "harnessos-sbom/1",
    "architecture": "aarch64",
    "channel": "beta",
    "harnessos_version": os.environ.get("HARNESSOS_VERSION", "unknown"),
    "generated_at": int(os.environ.get("SOURCE_DATE_EPOCH", "0")),
    "pinned": {
        "kernel": kernel,
        "kernel_sha256": os.environ.get("KERNEL_SHA256", ""),
        "llama_cpp_ref": llama,
        "llama_cpp_describe": os.environ.get("LLAMA_DESCRIBE", ""),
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
    cd "$OUT"
    files=(Image models.img state.img harnessos.img harnessos-a.img harnessos-b.img \
        installer-arm64.iso)
    [ -f installer-arm64.img ] && files+=(installer-arm64.img)
    sha256sum "${files[@]}" sbom.json > SHA256SUMS
)
log "sbom: $OUT/sbom.json ($(python3 -c 'import json,sys;print(len(json.load(open(sys.argv[1]))["packages"]))' "$OUT/sbom.json") packages)"
log "checksums: $OUT/SHA256SUMS"
