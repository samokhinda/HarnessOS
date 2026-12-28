# Developer project templates

These templates are copied into the guest at `/usr/share/harness/templates/developer`.
They are starting points for `dev.build`:

- `runtime/build.sh` — minimal runtime package (`runtime.json` + `bin/`);
- `tool/build.sh` — minimal stdio tool package (`tool.toml` + executable);
- `mcp/build.sh` — minimal MCP tool package (`transport = "mcp"`).

Each script runs inside the build sandbox with:
`HARNESS_BUILD_KIND`, `HARNESS_BUILD_NAME`, `HARNESS_BUILD_VERSION`,
`HARNESS_BUILD_OUT`. Write the finished package into `$HARNESS_BUILD_OUT`, then
sign it with `pkg.sign` and install it with `dev.install`.

Toolchain runtimes (`rust-toolchain`, `c-toolchain`, `build-base`) are ordinary
signed runtime packages installed under `/var/lib/harness/runtimes`.
