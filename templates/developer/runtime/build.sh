#!/bin/sh
set -eu
name="${HARNESS_BUILD_NAME:-demo-runtime}"
version="${HARNESS_BUILD_VERSION:-0.1.0}"
out="${HARNESS_BUILD_OUT:?HARNESS_BUILD_OUT is required}"
mkdir -p "$out/payload/bin"
printf '{"name":"%s","version":"%s"}\n' "$name" "$version" > "$out/payload/runtime.json"
printf '#!/bin/sh\necho %s-ok\n' "$name" > "$out/payload/bin/$name"
chmod +x "$out/payload/bin/$name"
tar -czf "$out/$name.runtime" -C "$out/payload" runtime.json bin
