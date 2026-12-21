#!/usr/bin/env bash
# Architecture environment for the ARM64 build scripts.
#
# Works both natively (inside an arm64 container/host: no cross prefix) and on
# an x86_64 host with the Debian cross toolchain installed.
set -euo pipefail

ARCH=arm64
OUT_ARM="${OUT_ARM:-$REPO_ROOT/image/out-arm64}"

host_arch="$(uname -m)"
if [ "$host_arch" = "aarch64" ]; then
    CROSS_COMPILE="${CROSS_COMPILE-}"
else
    CROSS_COMPILE="${CROSS_COMPILE:-aarch64-linux-gnu-}"
fi

CC="${CC:-${CROSS_COMPILE}gcc}"
CXX="${CXX:-${CROSS_COMPILE}g++}"
OBJDUMP="${OBJDUMP:-${CROSS_COMPILE}objdump}"

mkdir -p "$OUT_ARM"
