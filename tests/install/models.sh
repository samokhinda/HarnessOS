#!/usr/bin/env bash
# Model catalog + download install: sha256, p5 contents, harness.toml patched.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"
INSTALL="${INSTALL:-target/release/harness-install}"
ARTIFACTS="${ARTIFACTS:-image/out}"
[ -x "$INSTALL" ] || { echo "models: build harness-install first"; exit 1; }
for tool in awk cut debugfs sha256sum python3; do command -v "$tool" >/dev/null || { echo "models: missing $tool"; exit 1; }; done
TMP="$(mktemp -d)"; PID=""
cleanup() { [ -n "$PID" ] && kill "$PID" 2>/dev/null || true; rm -rf "$TMP"; }
trap cleanup EXIT

# Catalog shape.
awk -F'|' '!/^#/ && NF { if (NF < 13) { print "bad catalog line: " $0 > "/dev/stderr"; exit 1 }
  if ($4 !~ /^https:\/\//) { print "bad url: " $0 > "/dev/stderr"; exit 1 }
  if ($5 !~ /^[0-9a-f]{64}$/) { print "bad sha: " $0 > "/dev/stderr"; exit 1 } }' installer/models.tsv
grep -q '^qwen3-0.6b-local|' installer/models.tsv
grep -q '^qwen3.5-4b|' installer/models.tsv
grep -q '^minicpm5-2b|' installer/models.tsv
grep -q '^gemma-4-e4b|' installer/models.tsv
grep -q '^granite-4.1-3b|' installer/models.tsv
grep -q '^qwen3.5-2b|' installer/models.tsv
grep -q '^qwen2.5-3b|' installer/models.tsv
grep -q '^qwen2.5-7b|' installer/models.tsv
echo "models: catalog OK"

mkdir -p "$TMP/http"; printf 'GGUF-CATALOG-TEST\n' > "$TMP/http/model.gguf"
sha=$(sha256sum "$TMP/http/model.gguf" | cut -d' ' -f1)
python3 -m http.server 18803 --bind 127.0.0.1 --directory "$TMP/http" >"$TMP/http.log" 2>&1 & PID=$!
sleep 1
truncate -s 3G "$TMP/target.img"
"$INSTALL" --target "$TMP/target.img" --artifacts "$ARTIFACTS" --yes --force \
    --model-url http://127.0.0.1:18803/model.gguf --model-sha256 "$sha" \
    --model-mb 128 --model-name qwen3.5-4b --model-ctx 8192 \
    --model-mem-mb 6144 --model-threads 2 >/dev/null
dd if="$TMP/target.img" of="$TMP/p2.img" bs=1M skip=65 count=256 status=none
dd if="$TMP/target.img" of="$TMP/p5.img" bs=1M skip=705 count=128 status=none
debugfs -R "cat /etc/harness.toml" "$TMP/p2.img" 2>/dev/null > "$TMP/harness.toml"
grep -q 'name = "qwen3.5-4b"' "$TMP/harness.toml"
grep -q 'ctx = 8192' "$TMP/harness.toml"
grep -q 'mem_budget_mb = 6144' "$TMP/harness.toml"
debugfs -R "cat model.gguf" "$TMP/p5.img" 2>/dev/null | grep -q 'GGUF-CATALOG-TEST'
# Offline GGUF file (e.g. from USB) without network.
mkdir -p "$TMP/local"; printf 'GGUF-LOCAL-TEST\n' > "$TMP/local/model.gguf"
local_sha=$(sha256sum "$TMP/local/model.gguf" | cut -d' ' -f1)
truncate -s 4G "$TMP/local-target.img"
"$INSTALL" --target "$TMP/local-target.img" --artifacts "$ARTIFACTS" --yes --force \
    --model-file "$TMP/local/model.gguf" --model-sha256 "$local_sha" \
    --model-mb 128 --model-name local-model --model-ctx 8192 \
    --model-mem-mb 4096 --model-threads 2 >/dev/null
dd if="$TMP/local-target.img" of="$TMP/lp2.img" bs=1M skip=65 count=256 status=none
dd if="$TMP/local-target.img" of="$TMP/lp5.img" bs=1M skip=705 count=128 status=none
debugfs -R "cat /etc/harness.toml" "$TMP/lp2.img" 2>/dev/null | grep -q 'name = "local-model"'
debugfs -R "cat model.gguf" "$TMP/lp5.img" 2>/dev/null | grep -q 'GGUF-LOCAL-TEST'
echo "models: offline file OK"

# Download timeout must fail fast on a bad URL.
truncate -s 4G "$TMP/timeout.img"
start=$(date +%s)
set +e
timeout 40 "$INSTALL" --target "$TMP/timeout.img" --artifacts "$ARTIFACTS" --yes --force \
    --model-url http://10.255.255.1/model.gguf --download-timeout 2 --model-mb 128 \
    >"$TMP/timeout.log" 2>&1
rc=$?
set -e
elapsed=$(( $(date +%s) - start ))
[ "$rc" -ne 0 ] || { echo "models: timeout test unexpectedly succeeded" >&2; exit 1; }
[ "$elapsed" -le 30 ] || { echo "models: timeout too slow (${elapsed}s)" >&2; exit 1; }
grep -q "download failed or timed out" "$TMP/timeout.log" || { echo "models: timeout message missing" >&2; cat "$TMP/timeout.log" >&2; exit 1; }
echo "models: download timeout OK (${elapsed}s)"

echo "models: PASS (catalog, sha256, p5, harness.toml, offline file, timeout)"
