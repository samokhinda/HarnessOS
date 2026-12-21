#!/usr/bin/env bash
# Verify the tool sandbox on a Linux host/CI runner with landlock available.
#
#   ./tests/sandbox/sandbox.sh
#
# Checks:
#   - a tool may read /work (manifest permissions.read)
#   - a tool may NOT read /etc/passwd (landlock EACCES)
# Uses the test-only `probe.read` tool, which performs no policy checks of its own.
#
# Docker note: run with --security-opt seccomp=unconfined so the landlock
# syscalls are not filtered by the container runtime.
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"

TOOLD="target/release/toold"
HARNESSCTL="target/release/harnessctl"
TOOLS_SRC="image/out/rootfs-a/usr/lib/harness/tools"

[ -x "$TOOLD" ] || { echo "sandbox: build harness binaries first (make binaries)" >&2; exit 1; }
[ -x "$HARNESSCTL" ] || { echo "sandbox: build harnessctl first" >&2; exit 1; }
[ -d "$TOOLS_SRC" ] || { echo "sandbox: build slots first (make slots)" >&2; exit 1; }

echo "sandbox: building probe tool"
# Static (crt-static) like the image tools: a dynamically linked probe cannot
# exec under landlock — the ELF loader /lib64/ld-linux-x86-64.so.2 and libc.so
# are outside the sandbox exec/read rules, so execve fails with EACCES.
# Same split-flags pattern as the Makefile: static flags target-only.
CARGO_BUILD_RUSTFLAGS="-A linker_messages" \
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C target-feature=+crt-static -A linker_messages" \
cargo build --release --target x86_64-unknown-linux-gnu \
    --manifest-path tools/probe/Cargo.toml >/dev/null

TMP="$(mktemp -d)"
chmod 755 "$TMP"  # the tool runs as uid 60000 and must traverse it
cleanup() {
    kill "$TPID" 2>/dev/null || true
    rm -rf "$TMP"
    rm -f /work/harnessos-sandbox.txt
}
trap cleanup EXIT

cp -a "$TOOLS_SRC" "$TMP/tools"
mkdir -p "$TMP/tools/probe.read"
cp tools/probe/target/x86_64-unknown-linux-gnu/release/probe "$TMP/tools/probe.read/"
cp tools/probe/tool.toml "$TMP/tools/probe.read/tool.toml"
chmod -R a+rX "$TMP/tools"  # sandboxed tool must be able to read/exec

mkdir -p /work
printf 'hello sandbox\n' > /work/harnessos-sandbox.txt
chmod 644 /work/harnessos-sandbox.txt

export HARNESSOS_TOOLS_SYSTEM_DIR="$TMP/tools"
export HARNESSOS_TOOLS_USER_DIR="$TMP/user"
export HARNESSOS_TOOLD_SOCKET="$TMP/tools.sock"

"$TOOLD" >"$TMP/toold.log" 2>&1 &
TPID=$!
sleep 1

if ! allowed="$("$HARNESSCTL" tool-call probe.read '{"path":"/work/harnessos-sandbox.txt"}' 2>&1)"; then
    echo "sandbox: read under /work FAILED:" >&2
    echo "$allowed" >&2
    cat "$TMP/toold.log" >&2 || true
    exit 1
fi
echo "$allowed" | grep -q "hello sandbox" || {
    echo "sandbox: unexpected content from /work:" >&2
    echo "$allowed" >&2
    exit 1
}
echo "sandbox: read /work OK"

if denied="$("$HARNESSCTL" tool-call probe.read '{"path":"/etc/passwd"}' 2>&1)"; then
    echo "sandbox: SECURITY FAILURE: /etc/passwd was readable by a sandboxed tool" >&2
    echo "$denied" >&2
    cat "$TMP/toold.log" >&2 || true
    exit 1
fi
echo "$denied" | grep -qiE "permission denied|denied|EACCES" || {
    echo "sandbox: /etc/passwd denied, but the error is unexpected:" >&2
    echo "$denied" >&2
    cat "$TMP/toold.log" >&2 || true
    exit 1
}
echo "sandbox: read /etc/passwd denied (landlock OK)"
echo "sandbox: PASS"
