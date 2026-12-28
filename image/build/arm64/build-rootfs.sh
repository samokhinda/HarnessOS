#!/usr/bin/env bash
# Build the ARM64 HarnessOS rootfs (busybox + static Rust user space).
#
# Native arm64. Sources:
#   - Rust binaries: build/arm64-rust/aarch64-unknown-linux-gnu/release
#   - busybox:       image/out-arm64/armroot/bin/busybox
#   - llama-server:  image/out-arm64/llama (static)
#   - kernel:        image/out-arm64/Image  -> /boot/Image
#
# Env: ROOTFS_OUT, BROKEN_HARNESSD=1, FORCE=1.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

require_linux

ROOTFS="${ROOTFS_OUT:-$OUT_ARM/rootfs}"
RUST="$BUILD_DIR/arm64-rust/aarch64-unknown-linux-gnu/release"
BUSYBOX="${BUSYBOX:-$OUT_ARM/armroot/bin/busybox}"
LLAMA="$OUT_ARM/llama/llama-server"

rm -rf "$ROOTFS"
mkdir -p "$ROOTFS"/{bin,sbin,etc,proc,sys,dev,run,tmp,root,boot,work,models} \
         "$ROOTFS"/var/log/harness "$ROOTFS"/var/lib/harness \
         "$ROOTFS"/usr/bin "$ROOTFS"/usr/sbin "$ROOTFS"/usr/lib/harness/tools
chmod 1777 "$ROOTFS/tmp"

[ -x "$BUSYBOX" ] || die "missing busybox: $BUSYBOX (run build-userland.sh)"
file "$BUSYBOX" | grep -q "ARM aarch64" || die "busybox is not aarch64: $BUSYBOX"
install -m 0755 "$BUSYBOX" "$ROOTFS/bin/busybox"
for applet in sh mount umount mkdir rmdir cat echo ls cp mv rm ln grep sed awk \
              ping cut tr head tail wc sort uniq hostname poweroff reboot sync sleep \
              ps dmesg free df du date id chmod chown touch od tty stty \
              uname whoami uptime ip route ifconfig \
              tar gzip gunzip find xargs wget nc setpriv su mdev udhcpc env; do
    ln -sf busybox "$ROOTFS/bin/$applet"
done

# Kernel opens /dev/console before devtmpfs exists.
mknod -m 600 "$ROOTFS/dev/console" c 5 1 2>/dev/null || true
mknod -m 666 "$ROOTFS/dev/null" c 1 3 2>/dev/null || true

cat > "$ROOTFS/etc/motd" <<'MOTD'
HarnessOS (ARM64) — AIOS research prototype.
Проверка: harnessctl health | Модели: harnessctl model list | Чат: harnessctl ask "..."
MOTD

install -m 0644 "$REPO_ROOT/harness.toml" "$ROOTFS/etc/harness.toml"
# ARM64 runs on HVF/KVM: give the model a real context window. The shared
# 4096 default leaves no room for the ~4k-token system prompt plus a task.
# Qwen3-0.6B with an 8192-token KV cache needs more than 2 GiB once
# llama-server allocates the per-slot compute buffers; four slots were
# observed to OOM in the llm cgroup and restart under load. Keep the larger
# budget and two slots for the ARM64 guest (4 GiB of guest RAM).
sed -i -e 's/^ctx = .*/ctx = 8192/' \
       -e 's/^parallel = .*/parallel = 2/' \
       -e 's/^mem_budget_mb = .*/mem_budget_mb = 4096/' \
       "$ROOTFS/etc/harness.toml"
printf 'harnessos\n' > "$ROOTFS/etc/hostname"
printf 'root:x:0:0:root:/root:/bin/sh\nharness-agent:x:60042:60042:Harness agent:/var/lib/harness/agents:/bin/sh\nharnessui:x:60043:60043:Harness UI:/var/lib/harnessui:/bin/sh\n' > "$ROOTFS/etc/passwd"
printf '/bin/sh\n' > "$ROOTFS/etc/shells"
printf 'root:x:0:\nharness-agent:x:60042:\nharnessui:x:60043:\n' > "$ROOTFS/etc/group"

# Core binaries (static Rust, built by build-rust.sh).
installed=0
for bin in pid1 harnessd agentd agent-runtime toold harnessctl llmgw webgw servicegw system-agent update-apply harnessui harnessui-broker; do
    src="$RUST/$bin"
    [ -x "$src" ] || { warn "missing ARM64 binary: $bin"; continue; }
    mode=0755
    [ "$bin" = "update-apply" ] && mode=4755
    install -m "$mode" "$src" "$ROOTFS/usr/lib/harness/$bin"
    installed=$((installed + 1))
done
[ "$installed" -ge 8 ] || die "too few ARM64 binaries installed ($installed); run make arm64-rust"

# Dynamic userland (bash/dash/git/rg/less/nano/dropbear/cryptsetup) with ldd
# libraries. The build container has the native arm64 packages installed.
install_dynamic() {
    local bin="$1"
    [ -x "$bin" ] || { warn "userland missing: $bin"; return 0; }
    install -Dm0755 "$bin" "$ROOTFS/usr/bin/$(basename "$bin")"
    while read -r lib; do
        [ -n "$lib" ] || continue
        [ -f "$lib" ] || continue
        local dest="$ROOTFS$lib"
        [ -f "$dest" ] && continue
        mkdir -p "$(dirname "$dest")"
        cp -L "$lib" "$dest"
    done < <(ldd "$bin" 2>/dev/null | awk '/=> \//{print $3} /^[[:space:]]*\/.*ld-linux/{print $1}')
}

if [ -x /bin/bash ]; then
    install_dynamic /bin/bash
    install -m 0755 /bin/bash "$ROOTFS/bin/bash"
fi
if [ -x /usr/bin/dash ]; then
    install_dynamic /usr/bin/dash
    install -m 0755 /usr/bin/dash "$ROOTFS/bin/dash"
    ln -sf dash "$ROOTFS/bin/sh"
fi

for bin in /usr/bin/git /usr/bin/rg /usr/bin/less /usr/bin/nano /usr/bin/diff /usr/bin/patch; do
    install_dynamic "$bin"
done
if [ -d /usr/lib/git-core ]; then
    mkdir -p "$ROOTFS/usr/lib"
    cp -a /usr/lib/git-core "$ROOTFS/usr/lib/"
fi
for dir in /usr/share/git-core /usr/share/nano; do
    [ -d "$dir" ] || continue
    mkdir -p "$ROOTFS$(dirname "$dir")"
    cp -a "$dir" "$ROOTFS$dir"
done

if [ -d /usr/lib/locale/C.utf8 ]; then
    install -d "$ROOTFS/usr/lib/locale"
    cp -a /usr/lib/locale/C.utf8 "$ROOTFS/usr/lib/locale/"
fi
for terminfo in /lib/terminfo /usr/share/terminfo /etc/terminfo; do
    if [ -d "$terminfo" ]; then
        install -d "$ROOTFS/usr/share/terminfo"
        cp -a "$terminfo/." "$ROOTFS/usr/share/terminfo/"
        break
    fi
done

cat > "$ROOTFS/etc/inputrc" <<'INPUTRC'
set input-meta on
set output-meta on
set convert-meta off
set enable-bracketed-paste on
INPUTRC
cat > "$ROOTFS/root/.bashrc" <<'BASHRC'
[ -f /etc/harness.rc ] && . /etc/harness.rc
export HISTFILE=/var/lib/harness/.bash_history
export HISTSIZE=500
export HISTCONTROL=ignoredups
if [ -n "$SSH_CONNECTION" ]; then
    harnessctl audit-event ssh-login "$SSH_CONNECTION" >/dev/null 2>&1
    trap 'harnessctl audit-event ssh-logout "$SSH_CONNECTION" >/dev/null 2>&1' EXIT
fi
BASHRC

# SSH (dropbear) and LUKS (cryptsetup) runtime.
if [ -x /usr/sbin/dropbear ]; then
    install -Dm0755 /usr/sbin/dropbear "$ROOTFS/usr/sbin/dropbear"
    while read -r lib; do
        [ -n "$lib" ] || continue
        [ -f "$lib" ] || continue
        dest="$ROOTFS$lib"
        [ -f "$dest" ] && continue
        mkdir -p "$(dirname "$dest")"
        cp -L "$lib" "$dest"
    done < <(ldd /usr/sbin/dropbear 2>/dev/null | awk '/=> \//{print $3} /^[[:space:]]*\/.*ld-linux/{print $1}')
    ln -sfn /var/lib/harness/ssh/dropbear "$ROOTFS/etc/dropbear"
    install -d -m0700 "$ROOTFS/root/.ssh"
fi
if [ -x /usr/sbin/cryptsetup ]; then
    install -Dm0755 /usr/sbin/cryptsetup "$ROOTFS/usr/sbin/cryptsetup"
    while read -r lib; do
        [ -n "$lib" ] || continue
        [ -f "$lib" ] || continue
        dest="$ROOTFS$lib"
        [ -f "$dest" ] && continue
        mkdir -p "$(dirname "$dest")"
        cp -L "$lib" "$dest"
    done < <(ldd /usr/sbin/cryptsetup 2>/dev/null | awk '/=> \//{print $3} /^[[:space:]]*\/.*ld-linux/{print $1}')
    mkdir -p "$ROOTFS/dev/mapper"
fi

# Name resolution configuration. glibc 2.41 resolves hostnames without separate
# libnss_* modules (verified in a chroot), but the files are read by agentd's
# landlock allowlist and by tools that parse them directly.
cat > "$ROOTFS/etc/nsswitch.conf" <<'NSS'
passwd: files
group: files
hosts: files dns
networks: files
NSS
cat > "$ROOTFS/etc/hosts" <<'HOSTS'
127.0.0.1 localhost harnessos
::1 localhost
HOSTS

# CA bundle for git/curl and busybox wget over HTTPS (Debian path).
if [ -f /etc/ssl/certs/ca-certificates.crt ]; then
    install -Dm0644 /etc/ssl/certs/ca-certificates.crt \
        "$ROOTFS/etc/ssl/certs/ca-certificates.crt"
fi

# DHCP hook used by pid1 (`busybox udhcpc -s /etc/udhcpc.script`) on bare metal;
# under QEMU user networking the same script applies the lease.
cat > "$ROOTFS/etc/udhcpc.script" <<'UDHCPC'
#!/bin/sh
case "$1" in
    deconfig)
        /bin/busybox ip addr flush dev "$interface" 2>/dev/null
        /bin/busybox ip link set "$interface" up
        ;;
    bound|renew)
        /bin/busybox ip addr add "$ip/$mask" dev "$interface"
        /bin/busybox ip route add default via "$router" dev "$interface"
        printf 'nameserver %s\n' $dns > /etc/resolv.conf
        ;;
esac
UDHCPC
chmod 0755 "$ROOTFS/etc/udhcpc.script"

# Compatibility path: the shared sandbox path lists were written for x86_64 and
# reference /lib64; glibc on aarch64 keeps the loader in /lib.
ln -sfn lib "$ROOTFS/lib64"
# `/usr/bin/env` is the usual shebang target in user scripts and git hooks.
ln -sf /bin/busybox "$ROOTFS/usr/bin/env"

# Web UI launcher (supervised by harnessd; headless systems still get the UI).
cat > "$ROOTFS/usr/lib/harness/start-ui" <<'SH'
#!/bin/sh
export HOME=/var/lib/harnessui
exec /usr/lib/harness/harnessui --listen 0.0.0.0:8090
SH
chmod 0755 "$ROOTFS/usr/lib/harness/start-ui"

# llama-server is static for ARM64: no runtime libs to copy.
if [ -x "$LLAMA" ]; then
    mkdir -p "$ROOTFS/usr/lib/harness/llama"
    install -m 0755 "$LLAMA" "$ROOTFS/usr/lib/harness/llama/llama-server"
    log "installed llama-server (static ARM64)"
else
    warn "llama-server missing: run make arm64-llama"
fi

[ -x "$ROOTFS/usr/lib/harness/pid1" ] || die "pid1 missing"
file "$ROOTFS/usr/lib/harness/pid1" | grep -qE 'statically linked|static-pie linked' \
    || die "pid1 is not statically linked"
install -m 0755 "$ROOTFS/usr/lib/harness/pid1" "$ROOTFS/init"

if [ "${BROKEN_HARNESSD:-0}" = "1" ]; then
    cat > "$ROOTFS/usr/lib/harness/harnessd" <<'BROKEN'
#!/bin/sh
echo "harnessd: this slot is deliberately broken (BROKEN_HARNESSD=1)" >&2
exit 1
BROKEN
    chmod 0755 "$ROOTFS/usr/lib/harness/harnessd"
    log "broken slot: harnessd replaced with a failing stub"
fi

# Tool packages: tool.toml + aarch64 binary in /usr/lib/harness/tools/<name>.
install_tool() {
    local dir="$1" bin="$2" name="$3"
    local src="$RUST/$bin"
    if [ ! -x "$src" ]; then
        warn "tool $name not built ($src)"
        return 0
    fi
    local dest="$ROOTFS/usr/lib/harness/tools/$name"
    mkdir -p "$dest"
    install -m 0755 "$src" "$dest/$bin"
    cp "$REPO_ROOT/$dir/tool.toml" "$dest/tool.toml"
    [ -f "$REPO_ROOT/$dir/args.schema.json" ] && cp "$REPO_ROOT/$dir/args.schema.json" "$dest/args.schema.json"
    log "installed tool $name"
}
install_tool tools/example-fs-read fs-read fs.read
install_tool tools/fs-write fs-write fs.write
install_tool tools/fs-edit fs-edit fs.edit
install_tool tools/calc calc calc
install_tool tools/http-fetch http-fetch http.fetch
install_tool tools/http-download http-download http.download
install_tool tools/git-fetch git-fetch git.fetch
install_tool tools/net-ping net-ping net.ping
install_tool tools/mcp-demo mcp-demo mcp-demo

# Commands on PATH.
for alias in harnessctl harnessd toold agentd harnessui harnessui-broker llmgw system-agent update-apply; do
    ln -sf "/usr/lib/harness/$alias" "$ROOTFS/usr/bin/$alias"
done
ln -sf /usr/lib/harness/harnessctl "$ROOTFS/usr/bin/help"
ln -sf /usr/lib/harness/harnessctl "$ROOTFS/usr/bin/version"

# Configs, trust, skills, templates.
cp "$REPO_ROOT/image/llmgw/default.json" "$ROOTFS/etc/llmgw.json"
cp "$REPO_ROOT/image/webgw/default.json" "$ROOTFS/etc/webgw.json"
mkdir -p "$ROOTFS/etc/harness/trust" "$ROOTFS/etc/harness/tls"
TRUST_DIR="${HARNESSOS_TRUST_DIR:-$REPO_ROOT/image/agents}"
if [ "${HARNESSOS_PRODUCTION:-0}" = "1" ]; then
    [ -n "${HARNESSOS_TRUST_DIR:-}" ] || die "production build requires HARNESSOS_TRUST_DIR"
    "$REPO_ROOT/scripts/check-production-trust.sh" "$TRUST_DIR"
fi
for kind in agent tool runtime; do
    install -m 0644 "$TRUST_DIR/$kind.pub" "$ROOTFS/etc/harness/trust/$kind.pub"
done
for extra in update.pub update-next.pub; do
    [ -f "$TRUST_DIR/$extra" ] && install -m 0644 "$TRUST_DIR/$extra" "$ROOTFS/etc/harness/trust/$extra"
done
AGENT_SIGNING_SEED="${HARNESSOS_AGENT_SIGNING_SEED:-}"
if [ "${HARNESSOS_PRODUCTION:-0}" = "1" ] && [ -z "$AGENT_SIGNING_SEED" ]; then
    die "production build requires HARNESSOS_AGENT_SIGNING_SEED"
fi
if [ -n "$AGENT_SIGNING_SEED" ]; then
    HARNESSCTL="$RUST/harnessctl"
    [ -x "$HARNESSCTL" ] || die "missing harnessctl for built-in manifest signing"
    expected="$(tr -d '[:space:]' < "$ROOTFS/etc/harness/trust/agent.pub")"
    actual="$("$HARNESSCTL" pkg pubkey --seed "$AGENT_SIGNING_SEED" | tr -d '[:space:]')"
    [ "$expected" = "$actual" ] || die "HARNESSOS_AGENT_SIGNING_SEED does not match agent.pub"
    mkdir -p "$ROOTFS/usr/share/harness/manifests"
    "$HARNESSCTL" agent builtin-manifests "$ROOTFS/usr/share/harness/manifests" --seed "$AGENT_SIGNING_SEED" >/dev/null
    log "installed production-signed built-in manifests"
elif ! cmp -s "$TRUST_DIR/agent.pub" "$REPO_ROOT/image/agents/agent.pub"; then
    die "non-dev agent.pub requires HARNESSOS_AGENT_SIGNING_SEED"
fi
mkdir -p "$ROOTFS/usr/share/harness/skills" "$ROOTFS/usr/share/harness/templates" "$ROOTFS/usr/share/harness/templates/developer"
cp -R "$REPO_ROOT/skills/." "$ROOTFS/usr/share/harness/skills/"
if [ -d "$REPO_ROOT/templates/developer" ]; then
    cp -R "$REPO_ROOT/templates/developer/." "$ROOTFS/usr/share/harness/templates/developer/"
    chmod +x "$ROOTFS"/usr/share/harness/templates/developer/*/build.sh 2>/dev/null || true
fi
install -m 0644 "$REPO_ROOT/image/templates/agent.v2.json" "$ROOTFS/usr/share/harness/templates/agent.v2.json"
[ -f "$REPO_ROOT/tests/agent/fixtures/demo-user.json" ] && \
    install -m 0644 "$REPO_ROOT/tests/agent/fixtures/demo-user.json" "$ROOTFS/usr/share/harness/demo-user.json"

mkdir -p "$ROOTFS/var/lib/harnessui"
chown 60043:60043 "$ROOTFS/var/lib/harnessui" 2>/dev/null || true
chmod 1777 "$ROOTFS/work"
printf 'hello from HarnessOS\n' > "$ROOTFS/work/ok.txt"
chmod 0644 "$ROOTFS/work/ok.txt"

# Kernel for the slot (GRUB loads (hd0,gptN)/boot/Image).
if [ -f "$OUT_ARM/Image" ]; then
    install -m 0644 "$OUT_ARM/Image" "$ROOTFS/boot/Image"
    log "installed kernel into slot /boot/Image"
else
    warn "kernel Image missing: run make arm64-kernel"
fi

cat > "$ROOTFS/etc/harness.rc" <<'EOS'
# HarnessOS interactive shell helpers
PS1='harnessos:/# '
help() { harnessctl help "$@"; }
EOS

touch "$ROOTFS/.harnessos-rootfs"
log "ARM64 rootfs: $ROOTFS ($(du -sh "$ROOTFS" | cut -f1), $installed binaries)"
