#!/usr/bin/env bash
# Build the HarnessOS model layer as an ext4 image.
#
# Default: MODEL=qwen3-0.6b-local — base image contains the bundled local model
# (Qwen3-0.6B Q8_0, ~610 MiB). SmolLM2-135M was too weak for the ReAct loop.
# Other local models stay on the model ISO and are installed from CD/USB.
# MODEL=multi builds the bundled model + Qwen3.5-0.8B for the model ISO.
# MODEL=qwen3.5-0.8b builds a single-model layer.
#
# Env: MODEL, MODEL_URL/MODEL_SHA256 (custom), MODEL_PATH (local file), FORCE=1.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

require_linux
need_cmd curl
need_cmd mkfs.ext4

MODEL="${MODEL:-qwen3-0.6b-local}"
OUT="$OUT_DIR/models.img"
STAGE="$OUT_DIR/model-stage"

names=()
files=()
urls=()
shas=()
sizes=()

add_model() {
    names+=("$1"); files+=("$2"); urls+=("$3"); shas+=("$4"); sizes+=("$5")
}

add_pinned() {
    add_model "$(versions_get model_name)" "$(versions_get model_file)" \
        "$(versions_get model_url)" "$(versions_get model_sha256)" \
        "$(versions_get model_size)"
}

case "$MODEL" in
    multi)
        add_pinned
        add_model "qwen3.5-0.8b" "$(versions_get qwen3_5_0_8b_file)" \
            "$(versions_get qwen3_5_0_8b_url)" "$(versions_get qwen3_5_0_8b_sha256)" \
            "$(versions_get qwen3_5_0_8b_size)"
        ;;
    "$(versions_get model_name)")
        add_pinned
        ;;
    mobilellm-r2-q4)
        add_model "mobilellm-r2-q4" "MobileLLM-R2-dense-Q4_K_M.gguf" "" "" ""
        ;;
    qwen3.5-0.8b)
        add_model "qwen3.5-0.8b" "$(versions_get qwen3_5_0_8b_file)" \
            "$(versions_get qwen3_5_0_8b_url)" "$(versions_get qwen3_5_0_8b_sha256)" \
            "$(versions_get qwen3_5_0_8b_size)"
        ;;
    *)
        : "${MODEL_URL:?MODEL_URL is required for a custom MODEL}"
        add_model "$MODEL" "${MODEL_FILE:-$(basename "$MODEL_URL")}" "$MODEL_URL" \
            "${MODEL_SHA256:-}" "${MODEL_SIZE:-}"
        ;;
esac

add_model "multilingual-e5-small" "$(versions_get embedding_e5_small_file)" \
    "$(versions_get embedding_e5_small_url)" "$(versions_get embedding_e5_small_sha256)" \
    "$(versions_get embedding_e5_small_size)"

mkdir -p "$CACHE_DIR/models"
for index in "${!files[@]}"; do
    file="${files[$index]}"
    url="${urls[$index]}"
    expected="${shas[$index]}"
    cache="$CACHE_DIR/models/$file"
    if [ -n "${MODEL_PATH:-}" ] && [ "$index" -eq 0 ]; then
        [ -f "$MODEL_PATH" ] || die "MODEL_PATH not found: $MODEL_PATH"
        cp "$MODEL_PATH" "$cache"
        log "imported ${names[$index]} from $MODEL_PATH"
    elif [ "${FORCE:-0}" = "1" ] || [ ! -f "$cache" ]; then
        [ -n "$url" ] || die "MODEL_URL is required for ${names[$index]}"
        log "downloading ${names[$index]}: $file"
        curl -fL --retry 3 --retry-delay 2 -o "$cache.part" "$url"
        mv "$cache.part" "$cache"
    fi
    if [ -z "$expected" ] && [ -n "${MODEL_PATH:-}" ] && [ "$index" -eq 0 ]; then
        expected="$(sha256sum "$cache" | awk '{print $1}')"
        shas[$index]="$expected"
    fi
    if [ -n "$expected" ]; then
        actual="$(sha256sum "$cache" | awk '{print $1}')"
        [ "$actual" = "$expected" ] || die "sha256 mismatch for $file (expected $expected, got $actual)"
    fi
done

rm -rf "$STAGE"
mkdir -p "$STAGE"
rm -f "$OUT"
total=0
manifest=""
for index in "${!files[@]}"; do
    cache="$CACHE_DIR/models/${files[$index]}"
    bytes="$(stat -c %s "$cache")"
    total=$((total + bytes))
    if [ "$index" -eq 0 ]; then
        dest="model.gguf"
    elif [ "${names[$index]}" = "multilingual-e5-small" ]; then
        dest="embedding.gguf"
    else
        dest="${files[$index]}"
    fi
    cp "$cache" "$STAGE/$dest"
    if [ -n "$manifest" ]; then manifest="$manifest,"; fi
    source="${urls[$index]}"
    [ -z "$source" ] && source="file://$MODEL_PATH"
    manifest="$manifest{\"name\":\"${names[$index]}\",\"file\":\"$dest\",\"size_bytes\":$bytes,\"sha256\":\"${shas[$index]}\",\"source\":\"$source\"}"
done

# ext4 journal/metadata headroom: ~128 MiB for the single bundled model,
# ~512 MiB for the multi-model layer.
overhead=64
if [ "$total" -gt $((1500 * 1024 * 1024)) ]; then
    overhead=512
elif [ "$total" -gt $((512 * 1024 * 1024)) ]; then
    overhead=128
fi
image_mb=$(( (total + 1024 * 1024 - 1) / (1024 * 1024) + overhead ))
printf '{"default":"model.gguf","models":[%s]}\n' "$manifest" > "$STAGE/manifest.json"
cat > "$STAGE/MODELS.txt" <<'TXT'
Qwen3-0.6B Q8_0 — default (model.gguf)
multilingual-e5-small Q4_K_M — memory embeddings (embedding.gguf)
Base image contains the bundled local model and the local embedding model.
Other local GGUFs are provided by the model ISO / USB / CD and selected with
`harnessctl model use`.
Licenses: Apache-2.0 (Qwen3, Qwen3.5), MIT (multilingual-e5-small)
TXT

truncate -s "${image_mb}M" "$OUT"
mkfs.ext4 -q -F -m 0 -L harnessos-models -d "$STAGE" "$OUT"
log "model layer: $OUT (${image_mb}M, ${#files[@]} models, ${total} bytes)"
