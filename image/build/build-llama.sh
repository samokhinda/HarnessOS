#!/usr/bin/env bash
# Build llama.cpp's llama-server for the HarnessOS image.
#
# Env:
#   LLAMA_CPP_REF   git ref to build (default: versions.toml pin, a commit SHA)
#   LLAMA_SRC       existing source tree (default: build/llama.cpp)
#   JOBS            parallel build jobs
#   FORCE=1         refetch and rebuild
#
# Output: image/out/llama/llama-server (+ any shared libs produced next to it)
#
# Portability: GGML_NATIVE=OFF alone still lets ggml enable AVX/AVX2/FMA/BMI2
# on x86, which SIGILLs under QEMU's `qemu64` CPU. All optional CPU extensions
# are therefore disabled explicitly so the binary runs on baseline x86-64.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

require_linux
need_cmd cmake
need_cmd git
need_cmd make

SRC="${LLAMA_SRC:-$BUILD_DIR/llama.cpp}"
BUILD="$BUILD_DIR/llama-build"
STAGE="$OUT_DIR/llama"
PINNED_REF="$(versions_get llama_cpp_ref || true)"
REF="${LLAMA_CPP_REF:-${PINNED_REF:-master}}"
REF_STAMP="$BUILD/.llama_ref"
JOBS="${JOBS:-$(nproc)}"

# Resolve the exact source commit before deciding to skip: a pinned build must
# never silently use a different llama.cpp revision.
if [ ! -d "$SRC/.git" ]; then
    log "cloning llama.cpp"
    git clone --depth 1 https://github.com/ggml-org/llama.cpp.git "$SRC" \
        || die "cannot clone llama.cpp"
fi
current_head="$(git -C "$SRC" rev-parse HEAD 2>/dev/null || true)"
if [ "$current_head" != "$REF" ]; then
    log "fetching llama.cpp $REF"
    git -C "$SRC" fetch --depth 1 origin "$REF" \
        || die "cannot fetch llama.cpp ref $REF"
    git -C "$SRC" checkout -q FETCH_HEAD
    current_head="$(git -C "$SRC" rev-parse HEAD)"
fi
if [ -n "$PINNED_REF" ] && [ "$REF" = "$PINNED_REF" ] && [ "$current_head" != "$PINNED_REF" ]; then
    die "llama.cpp commit mismatch: expected $PINNED_REF, got $current_head"
fi
if [ -n "$PINNED_REF" ] && [ "$REF" = "$PINNED_REF" ]; then
    log "llama.cpp pinned commit OK ($current_head)"
fi

stamp_value="$(cat "$REF_STAMP" 2>/dev/null || true)"
if [ -n "$stamp_value" ] && [ "$stamp_value" != "$REF" ]; then
    log "llama.cpp ref changed ($REF): reconfiguring"
    rm -rf "$BUILD"
fi
mkdir -p "$BUILD"
echo "$REF" > "$REF_STAMP"

if [ -x "$STAGE/llama-server" ] && [ "${FORCE:-0}" != "1" ]; then
    log "llama-server already built: $STAGE/llama-server"
    exit 0
fi

if [ ! -f "$BUILD/CMakeCache.txt" ] || [ "${FORCE:-0}" = "1" ]; then
    log "configuring llama.cpp"
    cmake -S "$SRC" -B "$BUILD" \
        -DCMAKE_BUILD_TYPE=Release \
        -DBUILD_SHARED_LIBS=OFF \
        -DLLAMA_CURL=OFF \
        -DGGML_OPENMP=OFF \
        -DGGML_NATIVE=OFF \
        -DGGML_AVX=OFF \
        -DGGML_AVX2=OFF \
        -DGGML_AVX512=OFF \
        -DGGML_AVX512_BF16=OFF \
        -DGGML_AVX512_VBMI=OFF \
        -DGGML_AVX512_VNNI=OFF \
        -DGGML_AVX_VNNI=OFF \
        -DGGML_FMA=OFF \
        -DGGML_F16C=OFF \
        -DGGML_BMI2=OFF \
        -DGGML_SSE42=OFF \
        -DGGML_AMX_TILE=OFF \
        -DLLAMA_BUILD_TESTS=OFF \
        -DLLAMA_BUILD_EXAMPLES=ON \
        -DLLAMA_BUILD_SERVER=ON >/dev/null
fi

log "building llama-server with $JOBS job(s)"
cmake --build "$BUILD" --target llama-server -j "$JOBS" >/dev/null 2>&1 \
    || die "llama.cpp build failed: cmake --build $BUILD --target llama-server -j $JOBS"

BIN="$BUILD/bin/llama-server"
[ -x "$BIN" ] || die "llama-server binary not found at $BIN"

rm -rf "$STAGE"
mkdir -p "$STAGE"
cp "$BIN" "$STAGE/llama-server"
# Keep shared libraries that llama.cpp may place next to the binary.
for lib in "$BUILD"/bin/*.so*; do
    [ -e "$lib" ] && cp "$lib" "$STAGE/" || true
done

log "llama-server: $STAGE/llama-server ($(du -h "$STAGE/llama-server" | cut -f1))"
if command -v file >/dev/null 2>&1; then
    file "$STAGE/llama-server" | sed 's/^/    /' >&2
fi
