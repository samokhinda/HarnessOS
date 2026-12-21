#!/usr/bin/env bash
# Build llama.cpp for ARM64: llama-server, llama-bench and llama-cli with NEON.
#
# The x86_64 image disables all SIMD so it runs on QEMU's `qemu64` CPU; ARM64 is
# the opposite: NEON is baseline and we want it. Native on arm64 or cross on
# x86_64.
#
# Env: LLAMA_SRC, FORCE=1, JOBS, STATIC=0 (dynamic build with staged libs).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

require_linux
need_cmd cmake
need_cmd "$CC"
need_cmd "$CXX"

REF="$(versions_get llama_cpp_ref)"
SRC="${LLAMA_SRC:-$BUILD_DIR/llama.cpp}"
BUILD="$BUILD_DIR/arm64-llama"
STAGE="$OUT_ARM/llama"
STATIC="${STATIC:-1}"

if [ ! -d "$SRC/.git" ]; then
    mkdir -p "$(dirname "$SRC")"
    log "cloning llama.cpp $REF"
    git clone https://github.com/ggml-org/llama.cpp.git "$SRC" >/dev/null 2>&1 \
        || die "cannot clone llama.cpp"
    git -C "$SRC" checkout -q "$REF" || die "cannot checkout $REF"
fi
mkdir -p "$STAGE"

CMAKE_EXTRA=()
if [ "$STATIC" = "1" ]; then
    CMAKE_EXTRA+=(-DCMAKE_EXE_LINKER_FLAGS=-static)
fi

if [ "${FORCE:-0}" = "1" ] || [ ! -f "$BUILD/CMakeCache.txt" ]; then
    log "configuring llama.cpp for ARM64 (NEON, static=$STATIC)"
    cmake -S "$SRC" -B "$BUILD" \
        -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_C_COMPILER="$CC" \
        -DCMAKE_CXX_COMPILER="$CXX" \
        -DCMAKE_SYSTEM_NAME=Linux \
        -DCMAKE_SYSTEM_PROCESSOR=aarch64 \
        -DBUILD_SHARED_LIBS=OFF \
        -DLLAMA_CURL=OFF \
        -DLLAMA_OPENSSL=OFF \
        -DGGML_OPENMP=OFF \
        -DGGML_NATIVE=OFF \
        -DGGML_CPU_ARM_ARCH=armv8-a \
        -DLLAMA_BUILD_TESTS=OFF \
        -DLLAMA_BUILD_EXAMPLES=ON \
        -DLLAMA_BUILD_SERVER=ON \
        "${CMAKE_EXTRA[@]}" >/dev/null
fi

log "building llama-server/llama-bench/llama-cli for ARM64"
cmake --build "$BUILD" --target llama-server llama-bench llama-cli llama-simple -j "${JOBS:-$(nproc)}" >/dev/null 2>&1 \
    || die "ARM64 llama.cpp build failed"

rm -rf "$STAGE"
mkdir -p "$STAGE"
for bin in llama-server llama-bench llama-cli llama-simple; do
    [ -x "$BUILD/bin/$bin" ] || die "missing $BUILD/bin/$bin"
    cp "$BUILD/bin/$bin" "$STAGE/$bin"
done

# Dynamic fallback: stage the loader and shared libs next to the binaries.
if ! file "$STAGE/llama-bench" | grep -q "statically linked"; then
    log "llama.cpp is dynamic: staging ARM64 loader/libs"
    mkdir -p "$STAGE/lib"
    loader="$("$CC" -print-file-name=ld-linux-aarch64.so.1)"
    [ -f "$loader" ] && cp "$loader" "$STAGE/lib/" || true
    for bin in "$STAGE/llama-server" "$STAGE/llama-bench" "$STAGE/llama-cli" "$STAGE/llama-simple"; do
        for lib in $("$OBJDUMP" -p "$bin" | awk '/NEEDED/{print $2}'); do
            path="$("$CC" -print-file-name="$lib")"
            [ -f "$path" ] && cp -n "$path" "$STAGE/lib/" || true
        done
    done
fi

log "llama.cpp ARM64: $STAGE"
