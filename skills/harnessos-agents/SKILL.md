---
name: harnessos-agents
description: How to create, install and connect a new agent on HarnessOS — from chat with agent.define, or from the root console with harnessctl.
groups: agents,apps
---

# HarnessOS: creating and connecting agents

An agent on HarnessOS is `ACB + manifest + process` (cgroup, socket, token,
state dir). You create it by describing *what it should do* — the OS compiles
the description into a signed `harness/v2` manifest, attenuating it against
your own capabilities. You never handle signing keys.

> **Apps vs agents.** `agent.define` with a `ui` contract and package
> installation are reserved for the built-in `a-app-manager` (load
> `harnessos-app-manager`). The assistant may still define ordinary
> non-UI agents (workers), as below.

## From chat (preferred)

1. Call `agent.define` with a draft:

```json
{"name":"xlsx-worker",
 "goal":"Convert every XLSX file in /work/in to one CSV per sheet in /work/out",
 "tools":["fs.read","fs.write","glob","grep","bash"],
 "paths":["/work"],
 "lifecycle":"ephemeral",
 "spawn":true}
```

2. The operator sees an approval card with the name, goal and the exact
   capability diff. Nothing is created before the operator approves.
3. The tool returns `{"id":"a-xlsx-worker","digest":"sha256:…","spawnable":true}`.
4. Start and use it:

```json
{"tool":"agent.spawn","arguments":{"manifest":"xlsx-worker"}}
{"tool":"agent.call","arguments":{"id":"a-worker-7","message":"Convert /work/in/report.xlsx"}}
```

`agent.spawn` returns a fresh child id (`a-worker-N`); pass that id to
`agent.call` / `agent.wait` / `agent.stop`.

## App UI (optional; app-manager only)

Only `a-app-manager` (or the root CLI) may create a draft with `ui` (see
`harnessos-app-manager`). A draft may carry `ui` for an A2UI application card. The UI must use the
`harnessos/basic/v1` catalog and every action must reference a tool already
in the draft:

```json
{"name":"debt-board",
 "goal":"Show and update the debt payoff plan",
 "tools":["fs.read","ui.update"],
 "paths":["/work"],
 "ui":{"protocol":"a2ui/1.0","catalog":"harnessos/basic/v1",
       "messages":[{"version":"1.0","createSurface":{
         "surfaceId":"main","catalogId":"harnessos/basic/v1"}}],
       "actions":{}}}
```

The created agent is `exposure:none`; the operator promotes it with
`agent promote ... --exposure user` and can select it with `agent use`.
Runtime UI updates need `ui.update` in the draft. For a right-dock widget
surface use `spec.ui.widget_messages`; it uses the same A2UI catalog,
actions and `ui.update` path as the main surface.

## MCP App UI

For a complex interactive UI, a package/local agent may use
`ui.protocol="mcp-app/1"` with one inline `index.html` asset instead of A2UI.
The iframe is sandboxed and has no direct network; use the `tools/call` bridge
and put every called tool in capabilities. See the `harnessos-mcp-app` skill.
MCP Apps are intended for package-agents in v1; local A2UI is the default.

## Rules the OS enforces

- The draft cannot exceed your own capabilities: tools, paths, network,
  runtimes, services, dependencies, model and resources are all attenuated.
  `network` entries must be covered by your parent; `runtimes`,
  `services` and `dependencies` may only repeat parent declarations; only the
  operator or app-manager may set a `schedule`. `http.fetch` works only if you
  have it.
- A created agent is installed with `exposure: none`. Making it the
  user-facing default is a separate root action (`agent use` / GUI
  "Сделать основным"); you cannot promote yourself or another agent.
- Creation is approval-gated. A spawn grant is issued only when the approved
  draft asked for `"spawn": true`, only for the exact digest, and expires
  after 24 h.
- You cannot read `/etc/harness/trust/*`, cannot sign manifests and cannot
  install `.oci` packages. That is by design: point the operator to the GUI
  or the root console instead.
- Limits: at most 32 locally defined agents, `max_children` and `max_depth`
  from your manifest still apply. Applications (drafts with `ui`), package
  installs and `app.*` lifecycle tools are reserved for `a-app-manager`.

## From the root console

```sh
harnessctl agent template --out /work/x.json   # valid skeleton, zero digest
harnessctl agent new xlsx-worker --goal "…" --tools fs.read,fs.write,glob,grep,bash \
    --paths /work --exposure none --lifecycle ephemeral --out /work/x.json
harnessctl agent validate /work/x.json         # digest, caps, budget
harnessctl agent create /work/x.json           # local T3 key: sign + install
harnessctl agent catalog                       # installed manifests
harnessctl agent use a-xlsx-worker             # make it the UI default (exposure=user)
harnessctl agent spawn xlsx-worker             # top-level run, no parent
harnessctl agent call a-xlsx-worker "task"     # send a task
```

For distribution outside this machine use the offline signer and an OCI
package (`harnessctl manifest sign --seed`, `harnessctl agent package`,
`harnessctl agent install oci:<dir>`); that path is root-only too.

## Errors you will see

| Error | Meaning / fix |
|---|---|
| `tool 'X' is not granted to you` | Remove it or ask the operator to widen your manifest. |
| `path '/…' is not covered by your path capabilities` | Use `/work` or a subdirectory of an allowed path. |
| `parent lacks Cap::Spawn for manifest digest` | No spawn grant: re-define with `"spawn": true` and approve. |
| `manifest is not installed` | `agent.define` did not complete (approval denied); define again. |
| `only exposure=user manifests can be the default agent` | Creation always yields `exposure:none`; the operator must promote it. |
