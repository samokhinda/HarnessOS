---
name: harnessos-developer
description: Build, sign and install HarnessOS tool, runtime and independent application packages from source using the root signing service and user-scope install policy.
groups: packages,apps,agents
---

# HarnessOS: developer build/sign/install

Use this skill for build, compile, sign and install tasks. The operator must
enable an explicit developer policy for the agent (`agent.policy`);
Full Access only removes approval prompts, it does not grant developer rights.

## Build

1. Put the source and a `build.sh` in a directory under `/work`.
2. Install or declare the needed runtime toolchain package (`rust-toolchain`,
   `c-toolchain`, `build-base`); runtimes are exposed read-only under
   `/var/lib/harness/runtimes/<name>/<version>` and their `bin/` is on PATH.
3. Call `dev.build`:

```json
{
  "source_dir": "/work/my-app",
  "kind": "tool",
  "name": "my-mcp",
  "version": "0.1.0",
  "command": "bash build.sh"
}
```

The build runs in an isolated sandbox with full network, no root and a
writable `/work/build`. Environment: `HARNESS_BUILD_KIND`,
`HARNESS_BUILD_NAME`, `HARNESS_BUILD_VERSION`, `HARNESS_BUILD_OUT`.
Write the package artifact into `$HARNESS_BUILD_OUT`.

## Sign

`pkg.sign` signs an artifact under `/work` through the root signing service:

```json
{"kind":"tool","path":"/work/build/a-app-manager/my-mcp-0.1.0/my-mcp.tool"}
```

The service uses the scoped key `tool-<agent>`, `runtime-<agent>` or
`agent-<agent>`; the private seed never leaves root. Unsigned artifacts cannot
be installed.

## Install (user-scope only)

`dev.install` verifies the signature and installs under `/var/lib/harness`:

- `.tool` → user-scope tools;
- `.runtime`/`.tar.gz`/`.tgz`/`.tar.zst` → user-scope runtimes;
- local app bundle/OCI → independent top-level application.

Never install into `/usr`, `/etc`, `/boot` or `/var/lib/harness/trust`, and
never request release keys.

## MCP

An MCP server is a signed `.tool` with `transport = "mcp"`. Other applications
may receive `mcp.<server>.*` only when the operator's developer policy lists
that server in `mcp_servers` (default is empty).

## Limits

No `.deb`/`.rpm`/`.apk` import, no `apt`/`dpkg` inside the guest. Native
libraries must be bundled into the package or supplied as a signed runtime.
