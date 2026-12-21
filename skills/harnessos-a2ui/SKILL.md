---
name: harnessos-a2ui
description: Build a valid HarnessOS A2UI 1.0 application surface (messages, components, actions, data binding, and generic ui.sources) and update it at runtime with ui.update. Use when creating an app-agent with `ui` or when a draft fails with A2UI schema/catalog/source errors.
groups: ui,apps
---

# HarnessOS A2UI 1.0: exact contract

HarnessOS does **not** use the generic a2ui.org envelope names
(`beginRendering`, `surfaceUpdate`, `dataModelUpdate`) or an external catalog
URL. Use the harness contract below; otherwise `agent.define` fails before
approval.

## Non-negotiables

- `protocol` is exactly `a2ui/1.0`.
- `catalog` is exactly `harnessos/basic/v1`.
- Each message has `version: "1.0"` and exactly one envelope:
  `createSurface`, `updateComponents`, `updateDataModel`, or `deleteSurface`.
- `actions` is an **object** mapping an action name to
  `{ "tool": "<tool>", "requires_approval": <bool> }`.
  It is not an array and has no `event`/`label` fields.
- A Button action is:
  `"action": {"event": {"name": "<action-name>", "context": {...}}}`.
- Select, TextField and Checkbox do **not** invoke actions. Bind their value to
  the data model with `{"@path": "/city"}`; use a Button to submit.
- Data binding is `{"@path": "/field"}`. The property `binding` does not exist.
- A List gets `children` (component ids), not `items`.
- A Button gets `child` (a Text component id), not `label`.
- Text `variant` supports `h2` and `muted` in the current renderer. There is
  no `display`/`caption`/`h1` styling yet; use `h2` for the large value.
- Every action tool must already be in the agent's `capabilities` (and in the
  draft `tools`); otherwise validation fails with
  `ui action ... outside the manifest capabilities`.

## Complete weather example

This is the full `ui` object for a weather app. The agent must also have
`weather.get` and `ui.update` in `tools`/capabilities; `weather.get` returns
structured current weather for the selected city.

```json
{
  "protocol": "a2ui/1.0",
  "catalog": "harnessos/basic/v1",
  "messages": [
    {
      "version": "1.0",
      "createSurface": {
        "surfaceId": "weather",
        "catalogId": "harnessos/basic/v1",
        "dataModel": {
          "city": "Новороссийск",
          "temperature": "— °C",
          "wind": "💨 Ветер: —",
          "humidity": "💧 Влажность: —",
          "feels": "🌡 Ощущается: —",
          "pressure": "🧭 Давление: —",
          "updated": "Обновление по кнопке"
        }
      }
    },
    {
      "version": "1.0",
      "updateComponents": {
        "surfaceId": "weather",
        "components": [
          {
            "id": "root",
            "component": "Column",
            "children": ["title", "city", "temp", "params", "updated", "refresh"]
          },
          {
            "id": "title",
            "component": "Text",
            "text": "Погода сейчас",
            "variant": "h2"
          },
          {
            "id": "city",
            "component": "Select",
            "label": "Город",
            "options": [
              "Новороссийск",
              "Москва",
              "Санкт-Петербург",
              "Краснодар",
              "Ростов-на-Дону",
              "Сочи",
              "Казань",
              "Екатеринбург",
              "Новосибирск",
              "Владивосток"
            ],
            "value": {"@path": "/city"}
          },
          {
            "id": "temp",
            "component": "Text",
            "text": {"@path": "/temperature"},
            "variant": "h2"
          },
          {
            "id": "params",
            "component": "Column",
            "children": ["wind", "humidity", "feels", "pressure"]
          },
          {
            "id": "wind",
            "component": "Text",
            "text": {"@path": "/wind"}
          },
          {
            "id": "humidity",
            "component": "Text",
            "text": {"@path": "/humidity"}
          },
          {
            "id": "feels",
            "component": "Text",
            "text": {"@path": "/feels"}
          },
          {
            "id": "pressure",
            "component": "Text",
            "text": {"@path": "/pressure"}
          },
          {
            "id": "updated",
            "component": "Text",
            "text": {"@path": "/updated"},
            "variant": "muted"
          },
          {
            "id": "refresh",
            "component": "Button",
            "child": "refresh_label",
            "action": {
              "event": {
                "name": "refresh",
                "context": {"city": {"@path": "/city"}}
              }
            }
          },
          {
            "id": "refresh_label",
            "component": "Text",
            "text": "Обновить"
          }
        ]
      }
    }
  ],
  "actions": {
    "refresh": {
      "tool": "weather.get",
      "requires_approval": false
    }
  }
}
```

## Action approval

A Button action runs through the agent runtime. If its tool/config gate or
`actions[<name>].requires_approval` requires approval, agentd creates a real
pending approval and the app shows a confirmation card; the same pending is
visible in `harnessctl approvals`. Approve/deny executes the tool or source
without an LLM turn. `requires_approval: false` does not bypass the tool's own
approval gate. `spec.access = "full"` skips routine non-irreversible tool
approval but never bypasses an explicit `requires_approval: true` or an
irreversible tool.

## Right-dock widget surface

`spec.ui.widget_messages` is an optional A2UI surface rendered in the OS right
dock when the operator pins the app. It uses the same catalog, validation,
actions, approval and `ui.update` path as `messages`. There is no `ui.widget`
tool.

## Runtime updates with ui.update

`ui.update` accepts 1–16 A2UI messages and validates them with the same
catalog:

```json
{
  "tool": "ui.update",
  "arguments": {
    "messages": [
      {
        "version": "1.0",
        "updateDataModel": {
          "surfaceId": "weather",
          "data": {
            "city": "Новороссийск",
            "temperature": "+12 °C",
            "wind": "💨 Ветер: 4 м/с, СВ",
            "humidity": "💧 Влажность: 78%",
            "feels": "🌡 Ощущается: +10 °C",
            "pressure": "🧭 Давление: 759 мм рт. ст.",
            "updated": "Обновлено 14:05"
          }
        }
      }
    ]
  }
}
```

Full components can be replaced with `updateComponents` (same component ids
are updated). To reset the surface, send `deleteSurface` and then
`createSurface` + `updateComponents`.

## Important: action result does not update the UI automatically

A Button action runs the mapped tool directly. The tool result is returned to
the UI as an observation, but it is **not** merged into the data model. The
tool or the agent turn must call `ui.update` (or a dedicated server-side tool
must emit `harness.ui`) to change the widget. A plain `http.fetch` action
without an agent turn will not update the temperature fields.

For a refresh button use a scoped tool such as `weather.get` that either:

1. performs the fetch and emits the resulting `harness.ui` update, or
2. is called by an agent turn that then calls `ui.update`.

Do not map the button to raw `http.fetch` unless the action context contains a
complete URL and a separate step parses the response.

## Generic data sources (no per-task tool)

An action can reference a declarative `ui.sources` entry instead of a tool:

```json
{
  "protocol": "a2ui/1.0",
  "catalog": "harnessos/basic/v1",
  "sources": {
    "weather": {
      "method": "GET",
      "url": "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}&current=temperature_2m,relative_humidity_2m",
      "allow": ["api.open-meteo.com"],
      "map": {
        "temperature": "current.temperature_2m",
        "humidity": "current.relative_humidity_2m"
      },
      "limit": 65536
    }
  },
  "actions": {
    "refresh": {"source": "weather", "requires_approval": false}
  }
}
```

- Source URL templates use `{name}` / `{nested.name}` from the Button
  `action.event.context` (values are already resolved from `@path`).
- `allow` is an explicit host allowlist; the action is rejected for any other
  host.
- `map` maps response JSON dot paths to data-model fields. The host applies
  the resulting `updateDataModel` to the surface automatically after a
  successful source action.
- A source app **must** have `http.fetch` in `tools`/capabilities; the source
  is executed through toold with the agent token and sandbox. There is no
  direct network access from the iframe.
- The source is part of the signed manifest; changing the URL/allowlist
  requires a new manifest signature/digest.

For city-dependent data, put the complete selected URL in the data model:
options are `{label, value}` strings, `Select` binds the string value, and the
Button context passes `{"url": {"@path": "/forecast_url"}}`; the source URL is
`"{url}"` with `allow` for the API host.

### Button/source result

`agent.ui.action` executes the source and returns
`{"status":"ok","data":{...}}`; the GUI merges `data` into the A2UI data
model. The iframe does not talk to the network itself.

## Message shapes

```json
{"version":"1.0","createSurface":{"surfaceId":"main","catalogId":"harnessos/basic/v1","components":[],"dataModel":{}}}
{"version":"1.0","updateComponents":{"surfaceId":"main","components":[]}}
{"version":"1.0","updateDataModel":{"surfaceId":"main","data":{}}}
{"version":"1.0","deleteSurface":{"surfaceId":"main"}}
```

## Catalog

Components: `Text`, `Card`, `Row`, `Column`, `List`, `Table`, `Button`,
`TextField`, `Select`, `Checkbox`, `Badge`, `Progress`, `Divider`, `Image`.

Functions: `formatDate`, `formatBytes`, `formatCurrency`, `openUrl`.

Allowed common props: `text`, `variant`, `label`, `value`, `options`,
`columns`, `rows`, `src`, `alt`, `tone`, `max`, `checked`, `disabled`,
`placeholder`, `type`.

## Limits

- 64 KiB A2UI payload, ≤64 messages, ≤200 components, depth ≤16,
  ≤32 actions, string ≤8 KiB, data model ≤64 KiB.
- Actions must reference tools in the agent's capabilities.
- The UI is data, not code: no HTML/JS; do not try to embed scripts.

## Anti-patterns that fail

| Wrong | Right |
|---|---|
| `catalog: "https://a2ui.org/catalog/1.0/basic"` | `catalog: "harnessos/basic/v1"` |
| `type: "beginRendering"` | `createSurface` |
| `type: "surfaceUpdate"` | `updateComponents` |
| `type: "dataModelUpdate"` | `updateDataModel` |
| `actions: [...]` | `actions: {name: {tool, requires_approval}}` |
| `actions: {refresh: {event: ...}}` | `actions: {refresh: {tool: "weather.get", requires_approval: false}}` |
| `{"binding":"/city"}` | `{"@path":"/city"}` |
| `List: {items: [...]}` | `List: {children: ["id1","id2"]}` |
| `Button: {label: "..."}` | `Button: {child: "label_id"}` + Text |
| `Select: {action: ...}` | Select only binds value; use a Button |
| `Text: {variant:"display"}` | `variant:"h2"` (or add a renderer variant) |
| raw `http.fetch` button | scoped `weather.get` that emits/updates the UI |
