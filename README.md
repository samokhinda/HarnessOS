# HarnessOS

**English** | [Русский](README.ru.md)

> Documentation is not included in this public build.

[![ci](../../actions/workflows/ci.yml/badge.svg)](../../actions/workflows/ci.yml)
[![arm64](../../actions/workflows/arm64.yml/badge.svg)](../../actions/workflows/arm64.yml)
![status: beta](https://img.shields.io/badge/status-beta-orange)
![license: MIT](https://img.shields.io/badge/license-MIT-blue)

**An operating system where the harness is the system layer.** The model runs as a service, tools are installed as packages, permissions and budgets are enforced by the kernel, and every agent action is audited and reproducible.

**Status:** v1.12.6-beta.1 — **AIOS research prototype / beta**: x86_64 and ARM64, UEFI/GPT, A/B slots with rollback, ISO/USB installer, local/cloud LLM, native tools, SSH, web UI. API/ABI and disk layout may change; this is not a production OS.

## Screenshots

| Mission Control | A2UI widget |
|---|---|
| ![Mission Control](tests/ui/screenshots/p1-1440x900.png) | ![A2UI widget](tests/ui/screenshots/widgets-live-1440x900.png) |

## How it works

1. `pid1` mounts `/proc`, `/sys`, `/dev`, cgroup2, the shared state layer and model layer, starts `harnessd`, reaps children, and commits a healthy boot to `grubenv`; failed boots roll back to the other A/B slot.
2. `harnessd` parses `harness.toml`, supervises `llama-server`, `llmgw`, `webgw`, `toold`, `harnessui`, `sshd`, and system agents, and owns the control socket and per-agent lifecycle.
3. Every agent is an ACB with a signed `harness/v2` manifest. The manifest grants explicit path, tool, network and model capabilities; child agents are attenuated to their parent, and `agent.define`/app installation is approval-gated.
4. `agentd` runs the loop: conversation → `llama-server` or cloud `llmgw` → native tool calls → policy and approval → sandboxed `toold` → observation. Sessions, budgets, hierarchical memory and the audit hash chain live on the shared state layer.
5. `harnessui` renders agent windows, A2UI surfaces and MCP Apps; app-manager installs and updates application agents and OCI packages. The CLI and web UI are clients of the same control plane.

## Quick start

Requirements: Docker (for the image), Rust ≥ 1.74, Python ≥ 3.9, GNU make.

```bash
make validate
cargo test --workspace        # Linux/CI; Linux-only crates do not build on macOS
make bootstrap
make docker-build
make docker-smoke
```

Harness binaries are statically linked (`crt-static`). On Linux with `nasm`,
`qemu-system-x86`, `e2fsprogs`, and `rustc`, the same steps can be run directly:
`make _build && make smoke`.

## Layout

```
.
├── crates/                     # Rust workspace: pid1, harnessd, agentd, toold,
│                               # harnessui, agent-core, packages, memory, llm...
├── installer/                  # x86_64 UEFI installer + TUI
├── harness.toml                # default configuration
├── schemas/                    # JSON Schema: harness, agent, tool, audit, session...
├── tools/                      # .tool packages
├── image/
│   ├── build/                  # kernel, llama, model, rootfs, image, qemu, smoke
│   ├── kernel/config.fragment
│   └── rootfs/
├── scripts/validate-config.py
├── tests/                      # agent, ui, sandbox, eval, qemu, arm64, remote...
└── .github/workflows/ci.yml
```

## Components

- `pid1` — mounts, cgroup2, reaping, watchdog, console, health commit and A/B rollback.
- `harnessd` — service supervisor, health, limits, control socket, AgentManager.
- `agentd` — ReAct loop, native tools, SQLite sessions, budgets, approvals.
- `toold` — `.tool` registry and sandbox: landlock, seccomp, uid drop, rlimits, cgroup.
- `harnessui` — web UI, A2UI/MCP Apps, windows, widgets, access modes.
- `llmgw` and `webgw` — local/cloud LLM gateway and web-search gateway.
- `harnessctl` — control CLI, diagnostics, A/B slots and package installation.
- `agent-core` and `packages` — `harness/v2` manifest, capabilities and attenuation, PackageStore and package signatures.
- `harnessos-memory` — hierarchical memory, embedding rerank, compaction.

## Running

```bash
make console                  # ARM64 on Apple Silicon, x86 on Intel
make console ARCH=x86_64
make docker-run
```

- Console: `harnessos:/#`; leave QEMU with `Ctrl-A`, then `x`; shut down with `poweroff -f`.
- Web UI: <http://127.0.0.1:8090/>; token: `cat /run/harness/ui.token` in the guest console.
- SSH: ARM64 — `127.0.0.1:2223`, x86/Docker — `127.0.0.1:2222` (key-only; add a key with `harnessctl remote add-key`).

### Run the UI

1. Start the guest with `make console` or `make docker-run`.
2. Read the token in the guest console: `cat /run/harness/ui.token`.
3. Open `http://127.0.0.1:8090/?token=<token>` in the host browser. If the UI port was overridden, use that port instead.

## ARM64

```bash
make arm64-build-image
make arm64-stage1             # kernel, llama.cpp, Rust, initramfs
make arm64-stage2             # boot manager + rootfs + GPT + UEFI smoke
make arm64-console
make arm64-console-test
make arm64-rollback-test
make arm64-luks-test
make arm64-gates
make arm64-ci
```

ARM64 QEMU runs on the host (HVF/KVM). The web UI is available at
`http://127.0.0.1:8090/` (another port: `UI_PORT=8091 make arm64-console`).
Installer:

```bash
make arm64-installer-iso
AUTO=1 make arm64-installer-iso
make arm64-installer-media
make arm64-installer-test
make arm64-installer-media-test
```

## LLM

```bash
harnessctl llm list                 # local, deepseek + user profiles
harnessctl llm status
harnessctl llm test deepseek
harnessctl llm use deepseek
harnessctl llm set-key deepseek /path/to/key
harnessctl llm usage
```

`llama-server` listens on `127.0.0.1:8081`, `llmgw` on `127.0.0.1:8080`, and the embedding service on `127.0.0.1:8082`. The local model works without network. Cloud profiles require `data_egress=true` and a key in a `0600` file; new cloud profiles default to `data_egress=false`.

## Agents and tools

```bash
harnessctl agent-status
harnessctl ask "What is the capital of France?"
harnessctl ask --stream "…"
harnessctl chat
harnessctl tools
harnessctl tool-call calc '{"expression":"17*23"}'
toold install /path/to/calc.tool
toold list
```

Sessions are stored in SQLite (`sessions.db`, WAL) and survive reboot. Tools run in a sandbox; if landlock/seccomp is unavailable, the call is rejected (fail-closed). `TOOLD_ALLOW_UNSANDBOXED=1` is available for development.

### Tool scope and MCP grants

The model sees only `tool.search`, `tool.load`, `ask_user` and the operator's `pinned` list by default. `[tools] pinned` in `harness.toml` is the global default (`["todo_write"]`); `harnessctl agent pin <id> <tool...>` writes `<agent-state>/pinned.json`, which replaces the global list for that agent. `pinned` entries outside the agent's capabilities are dropped and logged as `tool.scope reason=invalid`.

Other tools are loaded on demand: `tool.search` returns names, summaries and compact parameters and loads the hits into the next model step (pass `load=false` to only list them), `tool.load` preloads 1–8 names, and a capability-allowed call that is not visible is auto-promoted after schema validation. Visibility is only a prompt optimization; capability (`tools.enabled` ∩ capability token) remains the enforcement boundary. `[tools] max_on_demand` (8) and `scope_budget_bytes` (6000) bound the on-demand set, evicting the oldest on-demand tool, never core or pinned tools. On-demand state resets when the manifest digest or capability token changes.

MCP tools are never granted by default. Operators grant `mcp.*`, `mcp.<server>.*` or `mcp.<server>.<tool>` (for example in `tools.override.json` / agent settings). The agent settings dialog groups the capability tools, provides a separate `pinned` picker (always visible to the model), lists installed MCP servers and their tools with checkboxes, and has a button to connect all system-installed MCP servers. The desktop has an MCP catalog folder showing every installed server and tool; the image preinstalls `mcp-demo` with `echo` and offline deterministic `weather` tools; agent drafts may only repeat a subset of the parent's grants. `toold tools/list` takes an `mcp_servers` filter and starts only the requested servers, and `harnessctl tools` still lists the global MCP catalog. `tools/tool_scope_report.py` summarizes tools/step, KB/step and scope changes from session transcripts; reference scenarios live in `tests/eval/tool_scope_scenarios.toml`.

## Audit

```bash
harnessctl logs --verify
harnessctl logs --tail 20
harnessctl replay <session>
harnessctl eval --limit 3
```

The log `/var/lib/harness/audit.jsonl` is append-only JSONL with a hash chain. `stop`/`start` manage services without restarting `harnessd`.

## Observability / OpenTelemetry

HarnessOS emits OpenTelemetry GenAI spans, metrics and exception events following
the [GenAI semantic conventions](https://github.com/open-telemetry/semantic-conventions-genai)
(pinned to `v0.1.0`). Traces are written locally as JSONL (`otel.jsonl` per agent)
and can be exported to a loopback OTLP collector via `HARNESS_OTEL_OTLP_ENDPOINT`
(`/v1/traces`); metrics and logs use `HARNESS_OTEL_OTLP_METRICS_ENDPOINT` and
`HARNESS_OTEL_OTLP_LOGS_ENDPOINT` respectively. Content capture is off by default
and is controlled by `OTEL_INSTRUMENTATION_GENAI_CAPTURE_CONTENT`
(`NO_CONTENT`, `SPAN_ONLY`, `EVENT_ONLY`, `SPAN_AND_EVENT`).

See [docs/observability.md](docs/observability.md) for the operation/attribute/metric
mapping, environment variables and limitations.

## Build and release

```bash
make model                    # Qwen3-0.6B Q4_K_M + embedding
make model MODEL=multi        # + Qwen3.5-0.8B
make slots
make run SLOT=a
make ab-deploy SLOT=b
make rollback
make sbom
make soak ITER=200
make release
make installer-media
make installer-iso
make installer-media-test
```

`state.img` is the shared ext4 layer for sessions, audit, and user tools.
`models.img` contains `model.gguf`, `embedding.gguf`, and `manifest.json`.

```bash
make arm64-release
make arm64-release-test
```

## Security

- deny-by-default: actions outside policy are rejected;
- tools are separate processes with their own uid, cgroup, seccomp, and landlock;
- agents have no ambient root; irreversible actions require approval;
- agent actions are written to an append-only hash-chained log and support replay.

## Contributing and license

Issues and PRs are welcome. Before publishing artifacts, run `bash scripts/prepublish-check.sh`.

MIT — see [LICENSE](LICENSE).

## Stage 1 — AIOS Core Runtime
- `/work` is a dedicated GPT partition (survives A/B and reboot); `storage.*` checkpoints/restore/cleanup plus a work quota live in `harnessd`.
- `spec.services` run under `AppServiceManager` with per-app uid 60100–60999, cgroup, health-check, restart policy and logs; `servicegw` publishes them at `/api/apps/<agent>/<service>/<port>/...`.
- The runtime layer `/usr/lib/harness/runtimes/<name>/<version>` is resolved by `harnessd` and exposed on the sandbox `PATH`; Rust/C toolchain binaries are supplied as Stage 3 runtime packages.
- Per-agent network enforcement derives the egress allowlist from `Capability::Net` ∩ `policies.allow_net`.
- Recurring `schedule.*` prompts are persisted per agent and advanced by `harnessd`.

## Stage 2 — Install and First Boot
- The installer writes GPT ESP + A/B + state + model + work (`--work-mb`), and installs HarnessBoot for installed-system A/B selection.
- `--dry-run` prints the plan without touching the target; target size, mounted-device and partition-table checks guard against accidental overwrites.
- x86_64 and ARM64 ISO/USB media support unattended (`AUTO=1`) and TUI installs; offline model files and online downloads are verified by sha256.
- Installed systems keep `/work` and state across OTA apply, two failed boots and rollback; pre-migration state is backed up before legacy agent-state migration.
- Optional LUKS2 state: `--state-luks-image` installs a prebuilt encrypted state image, unlocked with the key supplied via fw_cfg.
- Release signing and SBOM verification (M5) are completed after Stage 3.

## Stage 3 — Signed Packages
- One trust store (`/etc/harness/trust`) maps `key_id` to an Ed25519 public key, enforces package kind (`agent`/`tool`/`runtime`) and supports revoke/rotate plus dev/prod separation.
- `pkg verify/sign/pubkey`, `trust list/status/add/rotate/revoke/unrevoke` and typed verification errors (`missing_signature`, `unknown_key`, `wrong_kind`, `revoked_key`, `digest_mismatch`, `bad_signature`).
- `.tool` archives require a detached `<file>.sig` verified before extraction; verified install/update/rollback keeps the previous tool in a hidden backup.
- Runtime packages (`runtime.json` + signed archive) install to `/var/lib/harness/runtimes` only after verification and are exposed on the sandbox `PATH`; remove is denied while an installed agent requires the runtime.
- Agent OCI install/update resolves `dependencies` (version constraints, cycle detection) and auto-installs agent dependencies from the local catalog; tool/runtime requirements are resolved against installed packages.
- Package operations emit `package.verify`, `package.install`, `package.update`, `package.rollback`, `package.remove` and `package.denied` audit events; `pkg list/search/show` exposes key_id/digest/trust.

## Release
- Production releases use `HARNESSOS_PRODUCTION=1` and a separate `HARNESSOS_TRUST_DIR` (never the development keys in `image/agents`); `scripts/check-production-trust.sh` rejects dev keys and seed material.
- SBOM and release tarballs are reproducible (`SOURCE_DATE_EPOCH`); `make release` and `make arm64-release` produce `.tar.gz`, `.sha256`, and an Ed25519 `.sig` when `SIGNING_KEY` is set.
- Verify with `verify-release-signature.sh`, `verify.sh`, and the architecture release gates (`tests/release/x86_release.sh`, `tests/release/arm64_release.sh`). See [RELEASE-CHECKLIST.md](RELEASE-CHECKLIST.md).

## Stage 4 UI
- Login by token (`?token=` or the login screen; HttpOnly cookie, logout) and onboarding with health/model readiness.
- Chat parity: live turn status/timer, reasoning/call previews, server-side cancel, session stats/context, Goal bar, model effort/team options, full-access confirmation with `acknowledge:true`, slash commands and `@file` attachments.
- System views: Packages & trust (inventory, verify/install/remove/rollback), Services (app services, logs, start/stop/restart), Schedules (create/toggle/remove/run-now), Diagnostics/audit verify, Settings (SSH public keys, egress, trust roots, language).
- RU/EN catalogs are checked by `scripts/check-i18n.py`; Playwright gate: `make ui-stage4-test`; guest API contract gate: `tests/arm64/run_gate.sh tests/release/ui_api.py` (or `make arm64-ui-api-test` / `make docker-ui-api-test`).
- Agent settings expose a per-agent network allowlist (`host:port` entries or `*` for all hosts/ports), applied through a root-owned override and a fresh capability token; `a-assistant` and `a-app-manager` default to `*` when no override is set; bash stays offline.
- Signed package/built-in agents keep their verified manifest as the trust base; operator edits (goal, limits, paths, access, window, model/tools) are stored as root-owned, audited overrides in the state partition (`agent-overrides`, `agent-network`) and applied on restart.

## Stage 5 — Developer apps and skills
- Per-agent skill allowlist (`/var/lib/harness/agent-skills/<agent>.json`, API/UI `/api/agents/skills`) filters `skill.list`/`skill` through the capability token; `[]` hides all skills, `*` allows all.
- Operator-managed skills live in `/var/lib/harness/skills` (API `/api/skills`, System → Skills UI); skills are instructions only and never grant capabilities.
- Explicit developer policy (`/var/lib/harness/agent-policy/<agent>.json`, `/api/agents/policy`) enables `dev.build`, `pkg.sign` and `dev.install`; Full Access removes approval prompts but never grants these rights.
- `dev.build` runs in a toold sandbox with full network, UID 60042, Landlock, limits and read-only runtime trees; `pkg.sign` uses a root-owned scoped key (`tool-<agent>`/`runtime-<agent>`/`agent-<agent>`) registered in the trust store; `dev.install` installs signed tool/runtime/agent packages only under `/var/lib/harness`.
- `mcp_servers` in developer policy is an explicit operator catalog (empty by default) for MCP grants to independent applications; native `.deb`/`.rpm`/`.apk` import and `apt`/`dpkg` remain out of scope.
- Runtime templates are installed under `/usr/share/harness/templates/developer`; `scripts/package-runtime.sh` signs a prepared runtime payload. Guest developer gate: `tests/release/skills_api.py`.
