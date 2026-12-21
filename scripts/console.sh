#!/usr/bin/env bash
# Open the interactive HarnessOS console (root shell on ttyS0) in QEMU.
#
# Usage:
#   ./scripts/console.sh            # build prerequisites if needed, then run QEMU
#   ./scripts/console.sh --check    # only check prerequisites (no QEMU)
#   ./scripts/console.sh --rebuild  # rebuild Rust user space + slots + disk first
#   REBUILD=1 make console          # same via make
#
# The existing image is reused as is: source changes need an explicit rebuild.
# Exit from QEMU: Ctrl-A, then x.  Power off the guest: poweroff -f
#
# Cargo cache: the host ~/.cargo/registry (or CARGO_REGISTRY_DIR) is mounted
# into the ephemeral builder container, and CARGO_* settings are forwarded.
# Fast offline rebuild when dependencies are already cached:
#   CARGO_NET_OFFLINE=true SKIP_TOOLS=1 make console REBUILD=1
# Rebuild tools explicitly with FORCE_TOOLS=1 (may need network for tool crates).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

CHECK=0
REBUILD="${REBUILD:-0}"
case "${1:-}" in
    --check) CHECK=1 ;;
    --rebuild) REBUILD=1 ;;
    "") ;;
    *) echo "harnessos: unknown argument: $1 (use --check or --rebuild)" >&2; exit 2 ;;
esac

say() { printf '\033[1;34m[harnessos]\033[0m %s\n' "$*"; }
fail() {
    printf '\033[1;31m[harnessos]\033[0m %s\n' "$*" >&2
    exit 1
}

# Keep Cargo downloads persistent across the ephemeral build containers. The
# registry directory is platform-independent (it contains crate sources and
# the sparse index), so the host cache can be shared with the Linux builder.
# Override with CARGO_REGISTRY_DIR if a project-local cache is preferred.
cargo_registry_dir="${CARGO_REGISTRY_DIR:-${HOME:-}/.cargo/registry}"
if [ -z "$cargo_registry_dir" ] || [ ! -d "$cargo_registry_dir" ]; then
    cargo_registry_dir="$PWD/build/cargo-registry"
    mkdir -p "$cargo_registry_dir"
fi
cargo_docker_args=(-v "$cargo_registry_dir:/root/.cargo/registry")
# Forward every exported CARGO_* setting (timeouts, retries, offline, jobs)
# and the tool freshness switches into the builder container.
while IFS= read -r cargo_var; do
    case "$cargo_var" in
        CARGO_HOME|CARGO_TARGET_DIR) ;;
        CARGO_*) cargo_docker_args+=(-e "$cargo_var") ;;
    esac
done < <(compgen -e)
for cargo_var in SKIP_TOOLS FORCE_TOOLS; do
    if [ -n "${!cargo_var:-}" ]; then
        cargo_docker_args+=(-e "$cargo_var")
    fi
done

ensure_arm64_build_image() {
    if ! docker image inspect harnessos-build-arm64 >/dev/null 2>&1; then
        say "Собираю окружение сборки harnessos-build-arm64 (один раз, 1–3 минуты)..."
        docker build --platform linux/arm64 -t harnessos-build-arm64 \
            -f Dockerfile.build.arm64 .
    fi
}

if ! command -v docker >/dev/null 2>&1; then
    fail "Docker не найден. Установите Docker Desktop: https://www.docker.com/products/docker-desktop/"
fi
if ! docker info >/dev/null 2>&1; then
    fail "Docker Desktop не запущен. Запустите его и повторите: ./scripts/console.sh"
fi
say "Docker: OK"

if ! docker image inspect harnessos-build >/dev/null 2>&1; then
    say "Собираю окружение сборки harnessos-build (один раз, 1–3 минуты)..."
    docker build --platform linux/amd64 -t harnessos-build -f Dockerfile.build .
fi
say "Образ сборки: OK"

if [ "$CHECK" = "1" ]; then
    say "Проверка пройдена. Запуск консоли: ./scripts/console.sh"
    exit 0
fi

# ARM64: UEFI/HVF (macOS) or KVM (Linux) on the host. Inside Docker there is
# no hardware acceleration, so this path never runs QEMU in the container.
ARCH="${ARCH:-$(uname -m)}"
case "$ARCH" in
    arm64|aarch64)
        say "архитектура: ARM64 (host QEMU)"
        command -v qemu-system-aarch64 >/dev/null 2>&1 \
            || fail "qemu-system-aarch64 не найден (brew install qemu)"
        if [ ! -f image/out-arm64/harnessos.img ]; then
            ensure_arm64_build_image
            say "Собираю ARM64-артефакты (ядро, rootfs, llama.cpp, Rust, диск)..."
            docker run --rm --platform linux/arm64 "${cargo_docker_args[@]}" \
                -v "$PWD:/work" -w /work \
                harnessos-build-arm64 sh -c '
                    ./image/build/arm64/build-kernel.sh &&
                    ./image/build/arm64/build-userland.sh &&
                    ./image/build/arm64/build-llama.sh &&
                    ./image/build/arm64/build-rust.sh &&
                    ./image/build/arm64/build-boot.sh &&
                    ./image/build/arm64/build-slots.sh'
        elif [ "$REBUILD" = "1" ]; then
            ensure_arm64_build_image
            say "Пересобираю образ из текущих исходников (Rust + rootfs + слоты + диск)..."
            say "ВНИМАНИЕ: state-слой создаётся заново — сессии и агенты в госте будут сброшены."
            docker run --rm --platform linux/arm64 "${cargo_docker_args[@]}" \
                -v "$PWD:/work" -w /work \
                harnessos-build-arm64 sh -c '
                    ./image/build/arm64/build-rust.sh &&
                    ./image/build/arm64/build-slots.sh'
        elif [ -n "$(find crates harness.toml Cargo.toml Cargo.lock \
                -newer image/out-arm64/harnessos.img -type f -print -quit 2>/dev/null)" ]; then
            say "ВНИМАНИЕ: исходники новее image/out-arm64/harnessos.img — сейчас загрузится старая сборка."
            say "Пересоберите: make console REBUILD=1 (или ./scripts/console.sh --rebuild)"
        fi
        cat <<'EOF'

  ┌──────────────────────────────────────────────────────────────────────┐
  │  HarnessOS ARM64: UEFI/AAVMF → HarnessBoot → GRUB → Image             │
  │  Консоль: harnessos:/#   Выход из QEMU: Ctrl-A, затем x               │
  │  Выключение гостя: poweroff -f                                        │
  │  Веб-UI: http://127.0.0.1:8090/  (токен: cat /run/harness/ui.token)   │
  │  Другой порт UI: UI_PORT=8091 make console                            │
  └──────────────────────────────────────────────────────────────────────┘

EOF
        exec ./image/build/arm64/console.sh
        ;;
esac

if [ ! -f image/out/harnessos.img ] || [ ! -f image/out/models.img ] \
    || [ ! -x image/out/rootfs/usr/lib/harness/pid1 ]; then
    say "Готовлю артефакты (один раз, несколько минут)..."
    docker run --rm --platform linux/amd64 "${cargo_docker_args[@]}" \
        -v "$PWD:/work" -w /work harnessos-build \
        make -f Makefile _build
elif [ "$REBUILD" = "1" ]; then
    say "Пересобираю x86-образ из текущих исходников (Rust + rootfs + слоты + диск)..."
    docker run --rm --platform linux/amd64 "${cargo_docker_args[@]}" \
        -v "$PWD:/work" -w /work harnessos-build sh -c \
        'make -f Makefile binaries tools && make -f Makefile slots'
elif [ -n "$(find crates harness.toml Cargo.toml Cargo.lock \
        -newer image/out/harnessos.img -type f -print -quit 2>/dev/null)" ]; then
    say "ВНИМАНИЕ: исходники новее image/out/harnessos.img — сейчас загрузится старая сборка."
    say "Пересоберите: make console REBUILD=1 (или ./scripts/console.sh --rebuild)"
fi

# Remove a stale console container from a previous interrupted run: it keeps a
# write lock on image/out/harnessos.img and would make QEMU fail to start.
stale="$(docker ps --format '{{.ID}}|{{.Command}}' | awk -F'|' '/Makefile run/ {print $1}')"
if [ -n "$stale" ]; then
    say "Останавливаю зависший QEMU от предыдущего запуска..."
    docker rm -f $stale >/dev/null 2>&1 || true
fi

cat <<'EOF'
  ┌──────────────────────────────────────────────────────────────────────┐
  │  Сейчас откроется консоль HarnessOS внутри QEMU.                     │
  │                                                                      │
  │  Дождитесь приглашения:  harnessos:/#                                │
  │  (под эмуляцией загрузка занимает 10–20 секунд)                      │
  │                                                                      │
  │  SSH:       ssh -p 2222 -i <private-key> root@127.0.0.1              │
  │  UI:        http://127.0.0.1:8090/                                   │
  │  токен UI:  cat /run/harness/ui.token                                │
  │                                                                      │
  │  Полезное:  uname -a                                                 │
  │             harnessctl status                                        │
  │             ls /models                                               │
  │             poweroff -f                                              │
  │                                                                      │
  │  Выход из QEMU:  Ctrl-A, затем x                                     │
  └──────────────────────────────────────────────────────────────────────┘

EOF

exec docker run --rm -it --platform linux/amd64 -p 127.0.0.1:2222:2222 -p 127.0.0.1:8090:8090 -e HOSTFWD_ADDR=0.0.0.0 \
    -v "$PWD:/work" -w /work harnessos-build make -f Makefile run
