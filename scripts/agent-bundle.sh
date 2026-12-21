#!/usr/bin/env bash
# Pack/unpack a HarnessOS OCI agent application as one transport file.
#
#   agent-bundle.sh pack <manifest.json> <rootfs-dir> <out.tar.gz> --seed <hex>
#   agent-bundle.sh pack-dir <oci-layout-dir> <out.tar.gz>
#   agent-bundle.sh unpack <bundle.tar.gz> <destination-dir>
#   agent-bundle.sh install <bundle.tar.gz>
#
# `install` runs on HarnessOS and needs the normal harnessctl privileges.
# The bundle is transport only: signature verification still happens in
# harnessd against /etc/harness/trust/oci.pub (fallback agent.pub).
set -euo pipefail

usage() {
    sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'
    exit "${1:-2}"
}

need() { command -v "$1" >/dev/null 2>&1 || { echo "missing $1" >&2; exit 1; }; }

extract_bundle() {
    local file=$1 dest=$2
    mkdir -p "$dest"
    tar -xzf "$file" -C "$dest"
    printf '%s\n' "$dest"
}

cmd=${1:-}
case "$cmd" in
    pack)
        [ $# -ge 4 ] || usage
        manifest=$2 rootfs=$3 out=$4 seed=""
        shift 4
        while [ $# -gt 0 ]; do
            case "$1" in
                --seed) seed=${2:-}; shift 2 ;;
                *) echo "unknown option $1" >&2; exit 2 ;;
            esac
        done
        [ -n "$seed" ] || { echo "pack requires --seed <32-byte-hex>" >&2; exit 2; }
        need harnessctl; need tar
        tmp=$(mktemp -d)
        trap 'rm -rf "$tmp"' EXIT
        harnessctl agent package "$manifest" "$rootfs" "$tmp/pkg" --seed "$seed"
        tar -czf "$out" -C "$tmp/pkg" .
        echo "bundle: $out"
        ;;
    pack-dir)
        [ $# -eq 3 ] || usage
        src=$2 out=$3
        need tar
        [ -f "$src/index.json" ] && [ -f "$src/signature.json" ] || {
            echo "$src is not an OCI layout (index.json/signature.json missing)" >&2
            exit 1
        }
        tar -czf "$out" -C "$src" .
        echo "bundle: $out"
        ;;
    unpack)
        [ $# -eq 3 ] || usage
        need tar
        extract_bundle "$2" "$3"
        ;;
    install)
        [ $# -eq 2 ] || usage
        need harnessctl; need tar
        tmp=$(mktemp -d)
        trap 'rm -rf "$tmp"' EXIT
        pkg=$(extract_bundle "$2" "$tmp")
        harnessctl agent install "oci:$pkg"
        ;;
    -h|--help|help|"") usage 0 ;;
    *) echo "unknown command $cmd" >&2; usage ;;
esac
