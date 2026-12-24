#!/usr/bin/env bash
# Phase 3 installer gates: model download (sha256) and encrypted cloud profile.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"
INSTALL="${INSTALL:-target/release/harness-install}"
ARTIFACTS="${ARTIFACTS:-image/out}"
[ -x "$INSTALL" ] || { echo "phase3: build harness-install first"; exit 1; }
for tool in debugfs curl sha256sum python3; do command -v "$tool" >/dev/null || { echo "phase3: missing $tool"; exit 1; }; done
TMP="$(mktemp -d)"; PID=""
cleanup() { [ -n "$PID" ] && kill "$PID" 2>/dev/null || true; rm -rf "$TMP"; }
trap cleanup EXIT

echo "phase3: model download"
mkdir -p "$TMP/model"; printf 'GGUF-PHASE3-TEST\n' > "$TMP/model/model.gguf"
sha=$(sha256sum "$TMP/model/model.gguf" | cut -d' ' -f1)
python3 -m http.server 18802 --bind 127.0.0.1 --directory "$TMP/model" >"$TMP/http.log" 2>&1 &
PID=$!; sleep 1
truncate -s 4G "$TMP/model-target.img"
"$INSTALL" --target "$TMP/model-target.img" --artifacts "$ARTIFACTS" --yes --force \
    --slot-mb 512 --model-url http://127.0.0.1:18802/model.gguf --model-sha256 "$sha" --model-mb 64 >/dev/null
dd if="$TMP/model-target.img" of="$TMP/p5.img" bs=1M skip=1217 count=64 status=none
debugfs -R "cat model.gguf" "$TMP/p5.img" 2>/dev/null | grep -q "GGUF-PHASE3-TEST" || {
    echo "phase3: downloaded model missing from p5" >&2; exit 1; }

echo "phase3: encrypted cloud provider"
printf 'sk-phase3-test\n' > "$TMP/key"; printf 'correct horse battery\n' > "$TMP/pass"
truncate -s 4G "$TMP/provider-target.img"
"$INSTALL" --target "$TMP/provider-target.img" --artifacts "$ARTIFACTS" --yes --force \
    --slot-mb 512 --model-mb 64 --provider gate --provider-protocol openai \
    --provider-label 'Gate Cloud' --provider-base-url https://api.example.com/v1 \
    --provider-key-file "$TMP/key" \
    --provider-model gate-model --passphrase-file "$TMP/pass" >/dev/null
dd if="$TMP/provider-target.img" of="$TMP/p2.img" bs=1M skip=65 count=512 status=none
dd if="$TMP/provider-target.img" of="$TMP/p4.img" bs=1M skip=1089 count=128 status=none
# Base config keeps the deepseek test default; user profiles live in state overlay.
debugfs -R "cat /etc/llmgw.json" "$TMP/p2.img" 2>/dev/null | grep -q '"deepseek"'
debugfs -R "cat llm/profiles.json" "$TMP/p4.img" 2>/dev/null | grep -q '"gate"'
debugfs -R "cat llm/profiles.json" "$TMP/p4.img" 2>/dev/null | grep -q '"data_egress": true'
debugfs -R "cat llm/profiles.json" "$TMP/p4.img" 2>/dev/null | grep -q '"provider": "Gate Cloud"'
debugfs -R "cat llm/profiles.json" "$TMP/p4.img" 2>/dev/null | grep -q '"protocol": "openai"'
KEY_BLOB=$(debugfs -R "cat llm/gate.key" "$TMP/p4.img" 2>/dev/null)
echo "$KEY_BLOB" | grep -q '"kdf":"argon2id"' || { echo "phase3: key not encrypted" >&2; exit 1; }
echo "$KEY_BLOB" | grep -q 'sk-phase3-test' && { echo "phase3: plaintext key leaked" >&2; exit 1; }
echo "phase3: ssh key"
printf 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITESTKEY test@example\n' > "$TMP/sshkey"
truncate -s 4G "$TMP/ssh-target.img"
"$INSTALL" --target "$TMP/ssh-target.img" --artifacts "$ARTIFACTS" --yes --force \
    --slot-mb 256 --model-mb 64 --ssh-key-file "$TMP/sshkey" >/dev/null
dd if="$TMP/ssh-target.img" of="$TMP/sp2.img" bs=1M skip=65 count=256 status=none
debugfs -R "cat /root/.ssh/authorized_keys" "$TMP/sp2.img" 2>/dev/null \
    | grep -q 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITESTKEY test@example' || {
    echo "phase3: ssh key not installed" >&2; exit 1; }
debugfs -R "stat /root/.ssh/authorized_keys" "$TMP/sp2.img" 2>/dev/null \
    | grep -q '0600' || { echo "phase3: ssh key mode is not 0600" >&2; exit 1; }

echo "phase3: PASS (model sha256/p5, encrypted cloud key/profile in state, ssh key)"
