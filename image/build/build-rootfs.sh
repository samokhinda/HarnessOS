#!/usr/bin/env bash
# Build the minimal HarnessOS rootfs.
#
# Two modes:
#   ROOTFS_SRC=/path/to/lfs  - stage an existing LFS tree (path B of the plan);
#   default                  - build a busybox rootfs (static busybox required,
#                              e.g. `apt install busybox-static`).
#
# Env: FORCE=1 rebuilds, BUSYBOX=/path/to/busybox overrides detection.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

require_linux

ROOTFS="${ROOTFS_OUT:-$OUT_DIR/rootfs}"
ROOTFS_SRC="${ROOTFS_SRC:-}"
BUSYBOX="${BUSYBOX:-}"

skip_if_present "$ROOTFS/.harnessos-rootfs" "rootfs"

rm -rf "$ROOTFS"
mkdir -p "$ROOTFS"/{bin,sbin,etc,proc,sys,dev,run,tmp,root,boot,work,models} \
         "$ROOTFS"/var/log/harness "$ROOTFS"/var/lib/harness \
         "$ROOTFS"/usr/bin "$ROOTFS"/usr/sbin "$ROOTFS"/usr/lib/harness/tools
chmod 1777 "$ROOTFS/tmp"

if [ -n "$ROOTFS_SRC" ]; then
    [ -d "$ROOTFS_SRC" ] || die "ROOTFS_SRC is not a directory: $ROOTFS_SRC"
    need_cmd cp
    log "staging rootfs from $ROOTFS_SRC"
    cp -a "$ROOTFS_SRC/." "$ROOTFS/"
else
    if [ -z "$BUSYBOX" ]; then
        BUSYBOX="$(command -v busybox || true)"
    fi
    [ -n "$BUSYBOX" ] && [ -x "$BUSYBOX" ] \
        || die "busybox not found: apt install busybox-static or set BUSYBOX=/path/to/busybox"
    if command -v file >/dev/null 2>&1; then
        file "$BUSYBOX" | grep -q 'x86-64' \
            || die "busybox must be x86-64: $BUSYBOX"
    fi
    log "installing busybox from $BUSYBOX"
    install -m 0755 "$BUSYBOX" "$ROOTFS/bin/busybox"
    # Create applet links manually: `busybox --install` embeds the build path,
    # which is wrong for an image rootfs.
    for applet in sh mount umount mkdir rmdir cat echo ls cp mv rm ln grep sed awk \
                  ping \
                  cut tr head tail wc sort uniq hostname poweroff reboot sync sleep \
                  ps dmesg free df du date id chmod chown touch od tty stty \
                  uname whoami uptime \
                  ip route ifconfig \
                  tar gzip gunzip find xargs wget nc setpriv su; do
        ln -sf busybox "$ROOTFS/bin/$applet"
    done
fi

# Kernel opens /dev/console for init before devtmpfs is mounted, so the static
# nodes must exist in the image.
mknod -m 600 "$ROOTFS/dev/console" c 5 1 2>/dev/null || true
mknod -m 666 "$ROOTFS/dev/null" c 1 3 2>/dev/null || true

cat > "$ROOTFS/etc/motd" <<'MOTD'
HarnessOS — AIOS research prototype.
Первый запуск: harnessctl tutorial
Проверка: harnessctl doctor | Чат: harnessctl ask --stream "..." | Модели: harnessctl llm status
MOTD

if [ -f "$REPO_ROOT/harness.toml" ]; then
    install -m 0644 "$REPO_ROOT/harness.toml" "$ROOTFS/etc/harness.toml"
    log "installed /etc/harness.toml"
fi

printf 'harnessos\n' > "$ROOTFS/etc/hostname"
printf 'root:x:0:0:root:/root:/bin/bash\nharness-agent:x:60042:60042:Harness agent:/var/lib/harness/agents:/bin/bash\nharnessui:x:60043:60043:Harness UI:/var/lib/harnessui:/bin/sh\n' > "$ROOTFS/etc/passwd"
printf '/bin/sh\n/bin/bash\n' > "$ROOTFS/etc/shells"
printf 'root:x:0:\nharness-agent:x:60042:\nharnessui:x:60043:\n' > "$ROOTFS/etc/group"

# Harness core binaries, when already built on the host (stage 1+).
for bin in pid1 harnessd agentd agent-runtime system-agent update-apply toold harnessctl harnessui harnessui-broker webgw servicegw; do
    if [ -x "$REPO_ROOT/target/release/$bin" ]; then
        mode=0755
        [ "$bin" = "update-apply" ] && mode=4755
        install -m "$mode" "$REPO_ROOT/target/release/$bin" "$ROOTFS/usr/lib/harness/$bin"
        log "installed $bin"
    fi
done

# The web UI is part of the base image: harnessd supervises it as the
# `harnessui` service even on headless systems.
cat > "$ROOTFS/usr/lib/harness/start-ui" <<'SH'
#!/bin/sh
# Runs as harnessui (uid 60043); harnessd restarts it on exit.
export HOME=/var/lib/harnessui
exec /usr/lib/harness/harnessui --listen 0.0.0.0:8090
SH
chmod 0755 "$ROOTFS/usr/lib/harness/start-ui"
log "installed start-ui (web interface)"

# llama.cpp server and its shared runtime libraries (dynamic glibc build).
LLAMA_STAGE="$OUT_DIR/llama"
if [ -x "$LLAMA_STAGE/llama-server" ]; then
    mkdir -p "$ROOTFS/usr/lib/harness/llama"
    cp -a "$LLAMA_STAGE/." "$ROOTFS/usr/lib/harness/llama/"
    while read -r lib; do
        [ -n "$lib" ] || continue
        [ -f "$lib" ] || continue
        dest="$ROOTFS$lib"
        [ -f "$dest" ] && continue
        mkdir -p "$(dirname "$dest")"
        cp -L "$lib" "$dest"
    done < <(ldd "$ROOTFS/usr/lib/harness/llama/llama-server" 2>/dev/null \
             | awk '/=> \//{print $3} /^[[:space:]]*\/.*ld-linux/{print $1}')
    log "installed llama-server (+shared runtime libs)"
else
    log "llama-server not built: run 'make llama' for LLM support"
fi

# LUKS state layer: cryptsetup + runtime libs.
if [ -x /usr/sbin/cryptsetup ]; then
    install -Dm0755 /usr/sbin/cryptsetup "$ROOTFS/usr/sbin/cryptsetup"
    while read -r lib; do
        [ -n "$lib" ] || continue
        [ -f "$lib" ] || continue
        dest="$ROOTFS$lib"
        [ -f "$dest" ] && continue
        mkdir -p "$(dirname "$dest")"
        cp -L "$lib" "$dest"
    done < <(ldd /usr/sbin/cryptsetup 2>/dev/null \
             | awk '/=> \//{print $3} /^[[:space:]]*\/.*ld-linux/{print $1}')
    mkdir -p "$ROOTFS/dev/mapper"
    log "installed cryptsetup (LUKS state layer)"
fi

# SSH remote management: dropbear (dynamic) + runtime libs. Host keys are
# generated by `dropbear -R` into the shared state layer on first start.
if [ -x /usr/sbin/dropbear ]; then
    install -Dm0755 /usr/sbin/dropbear "$ROOTFS/usr/sbin/dropbear"
    while read -r lib; do
        [ -n "$lib" ] || continue
        [ -f "$lib" ] || continue
        dest="$ROOTFS$lib"
        [ -f "$dest" ] && continue
        mkdir -p "$(dirname "$dest")"
        cp -L "$lib" "$dest"
    done < <(ldd /usr/sbin/dropbear 2>/dev/null              | awk '/=> \//{print $3} /^[[:space:]]*\/.*ld-linux/{print $1}')
    ln -sfn /var/lib/harness/ssh/dropbear "$ROOTFS/etc/dropbear"
    install -d -m0700 "$ROOTFS/root/.ssh"
    log "installed dropbear (SSH remote management)"
else
    log "dropbear not installed: SSH remote management disabled"
fi

if [ -x "$ROOTFS/usr/lib/harness/pid1" ]; then
    if command -v file >/dev/null 2>&1; then
        file "$ROOTFS/usr/lib/harness/pid1" | grep -qE 'statically linked|static-pie linked' \
            || die "pid1 is not statically linked: run 'make binaries' (crt-static)"
    fi
    install -m 0755 "$ROOTFS/usr/lib/harness/pid1" "$ROOTFS/init"
    log "init: pid1"
else
    install -m 0755 "$REPO_ROOT/image/rootfs/init" "$ROOTFS/init"
    log "init: scaffold shell (pid1 not built)"
fi

if [ "${BROKEN_HARNESSD:-0}" = "1" ]; then
    cat > "$ROOTFS/usr/lib/harness/harnessd" <<'BROKEN'
#!/bin/sh
echo "harnessd: this slot is deliberately broken (BROKEN_HARNESSD=1)" >&2
exit 1
BROKEN
    chmod 0755 "$ROOTFS/usr/lib/harness/harnessd"
    log "broken slot: harnessd replaced with a failing stub"
fi

# Example tool, when already built.
TOOL_BUILD="$REPO_ROOT/tools/example-fs-read/target/release/fs-read"
if [ -x "$TOOL_BUILD" ]; then
    mkdir -p "$ROOTFS/usr/lib/harness/tools/fs.read"
    install -m 0755 "$TOOL_BUILD" "$ROOTFS/usr/lib/harness/tools/fs.read/fs-read"
    cp "$REPO_ROOT/tools/example-fs-read/tool.toml" \
       "$REPO_ROOT/tools/example-fs-read/args.schema.json" \
       "$ROOTFS/usr/lib/harness/tools/fs.read/"
    log "installed tool fs.read"
fi

# User-facing commands on PATH.
ln -sf /usr/lib/harness/harnessctl "$ROOTFS/usr/bin/harnessctl"
ln -sf /usr/lib/harness/harnessd "$ROOTFS/usr/bin/harnessd"
ln -sf /usr/lib/harness/toold "$ROOTFS/usr/bin/toold"
# Debian dash has no multibyte line editor: UTF-8 passes through the serial tty
# untouched (busybox ash mangles Cyrillic display/editing).
# bash provides history/arrow keys and UTF-8-aware readline; dash remains /bin/sh
# for POSIX scripts.
if [ -x /bin/bash ]; then
    install -m 0755 /bin/bash "$ROOTFS/bin/bash"
    while read -r lib; do
        [ -n "$lib" ] || continue
        [ -f "$lib" ] || continue
        dest="$ROOTFS$lib"
        [ -f "$dest" ] && continue
        mkdir -p "$(dirname "$dest")"
        cp -L "$lib" "$dest"
    done < <(ldd /bin/bash 2>/dev/null \
             | awk '/=> \//{print $3} /^[[:space:]]*\/.*ld-linux/{print $1}')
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
    log "installed bash for interactive console (history/UTF-8, SSH audit)"
fi

# bash/readline needs the locale archive and a terminfo entry. Without them
# LC_ALL=C.UTF-8 fails (the shell falls back to the C locale, counts UTF-8 as
# bytes), readline cannot see the terminal capabilities and the serial console
# mangles long/Cyrillic lines while editing.
# Minimal userland for the beta console/agent: git, ripgrep, less, nano,
# diff/patch. These are dynamic binaries; copy their ldd libraries the same way
# as bash/dropbear. The slot is 256 MiB, so keep this list intentionally small.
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
for bin in /usr/bin/git /usr/bin/rg /usr/bin/less /usr/bin/nano /usr/bin/diff /usr/bin/patch; do
    install_dynamic "$bin"
done
# git execs helpers from git-core; keep the whole directory (small).
if [ -d /usr/lib/git-core ]; then
    mkdir -p "$ROOTFS/usr/lib"
    cp -a /usr/lib/git-core "$ROOTFS/usr/lib/"
    if [ -x /usr/lib/git-core/git ]; then
        while read -r lib; do
            [ -n "$lib" ] || continue
            [ -f "$lib" ] || continue
            dest="$ROOTFS$lib"
            [ -f "$dest" ] && continue
            mkdir -p "$(dirname "$dest")"
            cp -L "$lib" "$dest"
        done < <(ldd /usr/lib/git-core/git 2>/dev/null | awk '/=> \//{print $3} /^[[:space:]]*\/.*ld-linux/{print $1}')
    fi
fi
for dir in /usr/share/git-core /usr/share/nano; do
    [ -d "$dir" ] || continue
    mkdir -p "$ROOTFS$(dirname "$dir")"
    cp -a "$dir" "$ROOTFS$dir"
done
log "installed userland: git/rg/less/nano/diff/patch"

if [ -d /usr/lib/locale/C.utf8 ]; then
    install -d "$ROOTFS/usr/lib/locale"
    cp -a /usr/lib/locale/C.utf8 "$ROOTFS/usr/lib/locale/"
    log "installed C.UTF-8 locale data"
else
    warn "C.UTF-8 locale data not found: console UTF-8 editing will degrade"
fi
for terminfo in /lib/terminfo /usr/share/terminfo /etc/terminfo; do
    if [ -d "$terminfo" ]; then
        install -d "$ROOTFS/usr/share/terminfo"
        cp -a "$terminfo/." "$ROOTFS/usr/share/terminfo/"
        log "installed terminfo database (from $terminfo)"
        break
    fi
done

if [ -x /usr/bin/dash ]; then
    install -m 0755 /usr/bin/dash "$ROOTFS/bin/dash"
    while read -r lib; do
        [ -n "$lib" ] || continue
        [ -f "$lib" ] || continue
        dest="$ROOTFS$lib"
        [ -f "$dest" ] && continue
        mkdir -p "$(dirname "$dest")"
        cp -L "$lib" "$dest"
    done < <(ldd /usr/bin/dash 2>/dev/null \
             | awk '/=> \//{print $3} /^[[:space:]]*\/.*ld-linux/{print $1}')
    ln -sf dash "$ROOTFS/bin/sh"
    log "installed dash as /bin/sh (UTF-8 friendly console)"
fi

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

ln -sf /usr/lib/harness/harnessctl "$ROOTFS/usr/bin/help"
ln -sf /usr/lib/harness/harnessctl "$ROOTFS/usr/bin/version"
mkdir -p "$ROOTFS/var/lib/harnessui"
chown 60043:60043 "$ROOTFS/var/lib/harnessui"
mkdir -p "$ROOTFS/boot"
if [ -f "$REPO_ROOT/image/out/bzImage" ]; then
    install -m 0644 "$REPO_ROOT/image/out/bzImage" "$ROOTFS/boot/bzImage"
    log "installed kernel into slot /boot/bzImage"
fi
mkdir -p "$ROOTFS/usr/share/harness/skills"
if [ -d "$REPO_ROOT/skills" ]; then
    cp -R "$REPO_ROOT/skills/." "$ROOTFS/usr/share/harness/skills/"
fi
mkdir -p "$ROOTFS/etc/harness/trust"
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
    HARNESSCTL="$REPO_ROOT/target/release/harnessctl"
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
mkdir -p "$ROOTFS/usr/share/harness"
install -m 0644 "$REPO_ROOT/tests/agent/fixtures/demo-user.json" "$ROOTFS/usr/share/harness/demo-user.json"
# Agent manifest template and the agent-forge skill are discoverable by the
# assistant and by humans on the console.
mkdir -p "$ROOTFS/usr/share/harness/templates" "$ROOTFS/usr/share/harness/templates/developer"
install -m 0644 "$REPO_ROOT/image/templates/agent.v2.json" "$ROOTFS/usr/share/harness/templates/agent.v2.json"
if [ -d "$REPO_ROOT/templates/developer" ]; then
    cp -R "$REPO_ROOT/templates/developer/." "$ROOTFS/usr/share/harness/templates/developer/"
    chmod +x "$ROOTFS"/usr/share/harness/templates/developer/*/build.sh 2>/dev/null || true
fi
ln -sf /usr/lib/harness/agentd "$ROOTFS/usr/bin/agentd"
ln -sf /usr/lib/harness/harnessui "$ROOTFS/usr/bin/harnessui"
ln -sf /usr/lib/harness/harnessui-broker "$ROOTFS/usr/bin/harnessui-broker"

chmod 1777 "$ROOTFS/work"
printf 'hello from HarnessOS\n' > "$ROOTFS/work/ok.txt"
chmod 0644 "$ROOTFS/work/ok.txt"

# Tool packages (system layer): built by `make tools`.
install_tool() {
    crate="$1"
    binary="$2"
    name="$3"
    src="$REPO_ROOT/$crate/target/release/$binary"
    if [ ! -x "$src" ]; then
        log "tool $name not built (run 'make tools')"
        return 0
    fi
    dest="$ROOTFS/usr/lib/harness/tools/$name"
    mkdir -p "$dest"
    install -m 0755 "$src" "$dest/$binary"
    cp "$REPO_ROOT/$crate/tool.toml" "$dest/tool.toml"
    if [ -f "$REPO_ROOT/$crate/args.schema.json" ]; then
        cp "$REPO_ROOT/$crate/args.schema.json" "$dest/args.schema.json"
    fi
    log "installed tool $name"
}

install_tool tools/calc calc calc
install_tool tools/http-fetch http-fetch http.fetch
install_tool tools/http-download http-download http.download
install_tool tools/git-fetch git-fetch git.fetch
install_tool tools/net-ping net-ping net.ping
install_tool tools/mcp-demo mcp-demo mcp-demo

# LLM gateway (local llama-server on 8081, optional cloud profile).
if [ -x "$REPO_ROOT/target/release/llmgw" ]; then
    install -m 0755 "$REPO_ROOT/target/release/llmgw" "$ROOTFS/usr/lib/harness/llmgw"
    cp "$REPO_ROOT/image/llmgw/default.json" "$ROOTFS/etc/llmgw.json"
    log "installed llmgw (local/cloud LLM gateway)"
fi
if [ -f "$REPO_ROOT/image/webgw/default.json" ]; then
    cp "$REPO_ROOT/image/webgw/default.json" "$ROOTFS/etc/webgw.json"
    log "installed webgw config"
fi
mkdir -p "$ROOTFS/etc/harness/tls"
if [ "${INSTALL_PROBE:-0}" = "1" ]; then
    install_tool tools/probe probe probe.read
fi

cat > "$ROOTFS/etc/harness.rc" <<'EOS'
# HarnessOS interactive shell helpers
PS1='harnessos:/# '
help() { harnessctl help "$@"; }
EOS

touch "$ROOTFS/.harnessos-rootfs"
log "rootfs: $ROOTFS ($(du -sh "$ROOTFS" | cut -f1))"
