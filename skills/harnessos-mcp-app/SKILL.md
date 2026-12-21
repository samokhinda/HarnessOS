---
name: harnessos-mcp-app
description: Create a HarnessOS MCP App (protocol mcp-app/1): one inline HTML file in a signed agent manifest, rendered in a sandboxed iframe; bridge tools/call to MCP tools. Use for complex interactive UI instead of A2UI.
groups: apps,ui,agents
---

# HarnessOS MCP App

An MCP App is **UI code** in an agent manifest, not a separate OS window:

```json
"ui": {
  "protocol": "mcp-app/1",
  "entry": "index.html",
  "assets": {
    "index.html": "<!doctype html>...inline CSS/JS...</html>"
  }
}
```

- v1: exactly one `entry`; assets are `.html` only (inline CSS/JS; no external
  scripts/fonts/images); HTML ≤512 KiB, total ≤1 MiB.
- The host serves `/api/ui/app/<digest>/index.html?cap=...` in
  `iframe sandbox="allow-scripts"` (no same-origin).
- CSP blocks direct network. Data/actions go through the bridge.
- Tools are checked against the agent manifest capabilities; approval still
  applies to dangerous tools.
- The manifest signs the HTML; changing the UI changes the digest.

## Minimal clock (no tools)

`index.html`:

```html
<!doctype html>
<html lang="ru"><head><meta charset="utf-8"><style>
body{margin:0;padding:16px;background:#10141a;color:#e8edf3;font:14px system-ui}
#clock{font-size:44px;font-weight:600;font-variant-numeric:tabular-nums}
button{margin-top:12px;padding:8px 14px;border-radius:8px;border:1px solid #3a4350;background:#1b222c;color:inherit}
</style></head><body>
<div id="clock">--:--:--</div>
<button id="refresh">Обновить</button>
<script>
const clock=document.getElementById('clock');
function tick(){clock.textContent=new Date().toLocaleTimeString('ru-RU',{timeZone:'Europe/Moscow',hour12:false});}
tick();setInterval(tick,1000);
document.getElementById('refresh').onclick=tick;
</script></body></html>
```

Agent manifest fragment:

```json
{
  "name": "mcp-clock",
  "goal": "Simple MCP clock application",
  "lifecycle": "persistent",
  "tools": [],
  "ui": {
    "protocol": "mcp-app/1",
    "entry": "index.html",
    "assets": {"index.html": "<the HTML above>"}
  }
}
```

Create locally through `agent.define` (draft) or root `harnessctl agent create`
(manifest); the child gets `exposure:none`; the operator promotes if needed.
For distribution use a signed OCI package (`agent package` / `agent install
oci:<dir>`).

## Bridge (when tools are needed)

Manifest capabilities must contain the tool, e.g. `weather.get`.

```html
<script>
let seq = 1;
const pending = new Map();

function rpc(method, params) {
  return new Promise((resolve, reject) => {
    const id = seq++;
    pending.set(id, { resolve, reject });
    parent.postMessage({ jsonrpc: "2.0", id, method, params }, "*");
  });
}

window.addEventListener("message", (event) => {
  if (event.source !== parent) return;
  const msg = event.data;
  if (!msg || msg.jsonrpc !== "2.0" || !msg.id) return;
  const waiter = pending.get(msg.id);
  if (!waiter) return;
  pending.delete(msg.id);
  if (msg.error) waiter.reject(new Error(msg.error.message || "rpc error"));
  else waiter.resolve(msg.result);
});

async function refresh() {
  const result = await rpc("tools/call", {
    name: "weather.get",
    arguments: { city: "Новороссийск" }
  });
  const text = (result.content && result.content[0] && result.content[0].text) || "{}";
  const data = JSON.parse(text);
  document.getElementById("temp").textContent = data.temperature + " °C";
}

(async () => {
  await rpc("ui/initialize", {
    protocolVersion: "1.0",
    appInfo: { name: "mcp-weather" }
  });
  parent.postMessage({
    jsonrpc: "2.0",
    method: "ui/notifications/initialized"
  }, "*");
})();
</script>
```

Methods handled by the host:

| method | meaning |
|---|---|
| `ui/initialize` | theme/locale/agent/tools |
| `ui/notifications/initialized` | handshake done |
| `tools/call` | call a tool from the agent capabilities |
| `ui/openLink` | open an https link in a new tab |
| `ui/resize` | request iframe height |

`tools/call` returns `{content:[{type:"text",text}],isError}`; a tool requiring
approval returns `approval_required` and must be confirmed by the operator.
The iframe never gets direct network or filesystem access.

## Rules

- Do not use external URLs/scripts; inline everything.
- Do not try `fetch()` from the iframe; use `tools/call`.
- Add every tool to `capabilities` and `tools`.
- Keep secrets out of HTML; the manifest is 0644.
- For data-driven apps, prefer A2UI `ui.sources` when the UI is simple; use
  MCP App when you need custom JS/HTML interaction.
