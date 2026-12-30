#!/bin/sh
set -eu
name="${HARNESS_BUILD_NAME:-demo-tool}"
version="${HARNESS_BUILD_VERSION:-0.1.0}"
out="${HARNESS_BUILD_OUT:?HARNESS_BUILD_OUT is required}"
mkdir -p "$out/pkg"
cat > "$out/pkg/tool.toml" <<TOML
name = "$name"
version = "$version"
description = "Demo tool"
exec = "/usr/lib/harness/tools/$name/$name"
transport = "stdio"

[permissions]
read = []
write = []
net = false

[limits]
mem_mb = 64
cpu_ms = 2000
pids = 8
fsize_mb = 8
TOML
printf '#!/bin/sh\nprintf "{\\"jsonrpc\\":\\"2.0\\",\\"id\\":1,\\"result\\":{\\"content\\":[{\\"type\\":\\"text\\",\\"text\\":\\"ok\\"}]}}\\n"\n' > "$out/pkg/$name"
chmod +x "$out/pkg/$name"
tar -czf "$out/$name.tool" -C "$out/pkg" tool.toml "$name"
