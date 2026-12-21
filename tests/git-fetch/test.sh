#!/usr/bin/env bash
# git.fetch snapshot integration test: successful extraction, archive limits and
# rejection of traversal/symlink entries.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"

TOOLD="./target/release/toold"
HARNESSCTL="./target/release/harnessctl"
TOOL="tools/git-fetch/target/release/git-fetch"
[ -x "$TOOLD" ] || { echo "git-fetch: build harness binaries first"; exit 1; }
[ -x "$HARNESSCTL" ] || { echo "git-fetch: harnessctl missing"; exit 1; }
[ -x "$TOOL" ] || cargo build --release --manifest-path tools/git-fetch/Cargo.toml >/dev/null

PORT="${GIT_FETCH_PORT:-18776}"
TMP="$(mktemp -d)"
WORK="$REPO_ROOT/.git-fetch-test-$$"
TPID=""
SPID=""
cleanup() {
    [ -n "$TPID" ] && kill "$TPID" 2>/dev/null || true
    [ -n "$SPID" ] && kill "$SPID" 2>/dev/null || true
    rm -rf "$TMP" "$WORK"
}
trap cleanup EXIT

mkdir -p "$TMP/www" "$TMP/tools/git.fetch" "$TMP/user" "$WORK"
python3 - "$TMP/www" <<'PY'
import io, sys, tarfile
root = sys.argv[1]
def add(tf, name, data=None, kind=tarfile.REGTYPE, link=None):
    ti = tarfile.TarInfo(name); ti.mode = 0o644; ti.type = kind
    if link is not None: ti.linkname = link
    if data is not None:
        ti.size = len(data); tf.addfile(ti, io.BytesIO(data))
    else:
        tf.addfile(ti)
with tarfile.open(root + "/repo.tar.gz", "w:gz") as tf:
    add(tf, "repo/README.md", b"hello-repo\n")
    add(tf, "repo/src/main.rs", b"fn main() {}\n")
with tarfile.open(root + "/traversal.tar.gz", "w:gz") as tf:
    add(tf, "repo/ok.txt", b"ok\n")
    add(tf, "../escape.txt", b"bad\n")
with tarfile.open(root + "/symlink.tar.gz", "w:gz") as tf:
    add(tf, "repo/ok.txt", b"ok\n")
    add(tf, "repo/link", kind=tarfile.SYMTYPE, link="/etc/passwd")
PY
python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$TMP/www" >"$TMP/http.log" 2>&1 &
SPID=$!
sleep 1

cp "$TOOL" "$TMP/tools/git.fetch/git-fetch"
cp tools/git-fetch/tool.toml "$TMP/tools/git.fetch/tool.toml"
sed "s|^allow_net = .*|allow_net = [\"127.0.0.1:$PORT\"]|" harness.toml > "$TMP/harness.toml"
export HARNESSOS_CONFIG="$TMP/harness.toml"
export HARNESSOS_TOOLS_SYSTEM_DIR="$TMP/tools"
export HARNESSOS_TOOLS_USER_DIR="$TMP/user"
export HARNESSOS_TOOLD_SOCKET="$TMP/tools.sock"
export TOOLD_ALLOW_UNSANDBOXED=1
"$TOOLD" >"$TMP/toold.log" 2>&1 &
TPID=$!
sleep 1

call() { "$HARNESSCTL" tool-call git.fetch "$1"; }
field() { python3 -c 'import json,sys; print(json.loads(json.load(sys.stdin)["content"][0]["text"])[sys.argv[1]])' "$1"; }

echo "git-fetch: success"
OUT="$(call "{\"url\":\"http://127.0.0.1:$PORT/repo.tar.gz\",\"path\":\"$WORK/repo\"}")"
[ "$(echo "$OUT" | field files)" = "2" ] || { echo "$OUT" >&2; exit 1; }
grep -qx 'hello-repo' "$WORK/repo/repo/README.md" || { echo "README mismatch" >&2; exit 1; }
grep -qx 'fn main() {}' "$WORK/repo/repo/src/main.rs" || { echo "source mismatch" >&2; exit 1; }
ARCHIVE_SHA="$(python3 -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest())' "$TMP/www/repo.tar.gz")"

echo "git-fetch: sha256"
OUT="$(call "{\"url\":\"http://127.0.0.1:$PORT/repo.tar.gz\",\"path\":\"$WORK/sha\",\"sha256\":\"$ARCHIVE_SHA\"}")"
[ "$(echo "$OUT" | field sha256)" = "$ARCHIVE_SHA" ]

echo "git-fetch: traversal rejected"
if OUT="$(call "{\"url\":\"http://127.0.0.1:$PORT/traversal.tar.gz\",\"path\":\"$WORK/traversal\"}" 2>&1)"; then
    echo "traversal unexpectedly succeeded: $OUT" >&2; exit 1
fi
test ! -e "$WORK/traversal"
test ! -e "$REPO_ROOT/escape.txt"

echo "git-fetch: symlink rejected"
if OUT="$(call "{\"url\":\"http://127.0.0.1:$PORT/symlink.tar.gz\",\"path\":\"$WORK/symlink\"}" 2>&1)"; then
    echo "symlink unexpectedly succeeded: $OUT" >&2; exit 1
fi
test ! -e "$WORK/symlink"

echo "git-fetch: quota"
if OUT="$(call "{\"url\":\"http://127.0.0.1:$PORT/repo.tar.gz\",\"path\":\"$WORK/quota\",\"max_bytes\":8}" 2>&1)"; then
    echo "quota unexpectedly succeeded: $OUT" >&2; exit 1
fi
test ! -e "$WORK/quota"

echo "git-fetch: overwrite"
if OUT="$(call "{\"url\":\"http://127.0.0.1:$PORT/repo.tar.gz\",\"path\":\"$WORK/repo\"}" 2>&1)"; then
    echo "existing destination unexpectedly overwritten: $OUT" >&2; exit 1
fi
OUT="$(call "{\"url\":\"http://127.0.0.1:$PORT/repo.tar.gz\",\"path\":\"$WORK/repo\",\"overwrite\":true}")"
[ "$(echo "$OUT" | field files)" = "2" ]

echo "git-fetch: PASS"
