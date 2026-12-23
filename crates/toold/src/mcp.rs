//! MCP (Model Context Protocol) adapter for `toold`.
//!
//! A manifest with `transport = "mcp"` points at an MCP server executable.
//! The server runs through the same `toold __sandbox_exec` path as every other
//! tool, speaks Content-Length framed JSON-RPC, and its tools are exposed as
//! `mcp.<server>.<tool>`. Policy/approval remain in the normal tool pipeline.

use crate::registry::Registry;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Mutex, OnceLock};

struct McpClient {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next_id: u64,
}

impl McpClient {
    fn start_with(
        tool: &crate::registry::InstalledTool,
        net: &crate::server::NetPolicy,
    ) -> Result<Self, String> {
        let manifest = &tool.manifest;
        let exe = std::env::current_exe().map_err(|err| err.to_string())?;
        let uid = crate::sandbox::uid_for_tool(manifest);
        let cgroup_name: String = manifest
            .name
            .chars()
            .map(|character| if character == '.' { '_' } else { character })
            .collect();
        let cgroup = std::path::PathBuf::from("/sys/fs/cgroup/harness/tools").join(cgroup_name);
        crate::sandbox::prepare_cgroup(&cgroup, manifest);
        let mut child = Command::new(exe)
            .arg("__sandbox_exec")
            .env("TOOLD_CHILD_TOOL", tool.exec())
            .env("TOOLD_CHILD_DIR", &tool.dir)
            .env(
                "TOOLD_CHILD_READ",
                manifest
                    .read
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(":"),
            )
            .env(
                "TOOLD_CHILD_WRITE",
                manifest
                    .write
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(":"),
            )
            .env("TOOLD_CHILD_NET", if manifest.net { "1" } else { "0" })
            .env(
                "HARNESSOS_HTTP_PROXY",
                if manifest.net {
                    crate::proxy::SOCKET_PATH
                } else {
                    ""
                },
            )
            .env(
                "TOOLD_CHILD_NET_PORTS",
                net.ports()
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(","),
            )
            .env("TOOLD_CHILD_ALLOW_NET", net.entries())
            .env("TOOLD_CHILD_UID", uid.to_string())
            .env("TOOLD_CHILD_FSIZE_MB", manifest.fsize_mb.to_string())
            .env("TOOLD_CHILD_MEM_MB", manifest.mem_mb.to_string())
            .env("TOOLD_CHILD_CPU_MS", manifest.cpu_ms.to_string())
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|err| format!("cannot start MCP server: {err}"))?;
        crate::sandbox::place_in_cgroup(child.id(), &cgroup);
        let input = child
            .stdin
            .take()
            .ok_or_else(|| "MCP server has no stdin".to_string())?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| "MCP server has no stdout".to_string())?;
        let mut client = Self {
            child,
            input,
            output: BufReader::new(output),
            next_id: 1,
        };
        let init = client.request(
            "initialize",
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {"name": "harnessos-toold", "version": env!("CARGO_PKG_VERSION")}
            }),
        )?;
        let _ = init;
        client.notify("notifications/initialized", json!({}))?;
        Ok(client)
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        write_frame(
            &mut self.input,
            &json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
        )?;
        let response = read_frame(&mut self.output)?;
        if let Some(error) = response.get("error") {
            return Err(format!("MCP {method}: {error}"));
        }
        response
            .get("result")
            .cloned()
            .ok_or_else(|| format!("MCP {method}: missing result"))
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        write_frame(
            &mut self.input,
            &json!({"jsonrpc":"2.0","method":method,"params":params}),
        )
    }

    fn list_tools(&mut self) -> Result<Vec<Value>, String> {
        let result = self.request("tools/list", json!({}))?;
        Ok(result
            .get("tools")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }

    fn call_tool(&mut self, tool: &str, arguments: &Value) -> Result<Value, String> {
        self.request("tools/call", json!({"name": tool, "arguments": arguments}))
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn write_frame(writer: &mut impl Write, value: &Value) -> Result<(), String> {
    let body = serde_json::to_vec(value).map_err(|err| err.to_string())?;
    write!(writer, "Content-Length: {}\r\n\r\n", body.len())
        .map_err(|err| format!("MCP write header: {err}"))?;
    writer
        .write_all(&body)
        .and_then(|_| writer.flush())
        .map_err(|err| format!("MCP write body: {err}"))
}

fn read_frame(reader: &mut impl BufRead) -> Result<Value, String> {
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .map_err(|err| format!("MCP read header: {err}"))?;
        if read == 0 {
            return Err("MCP server closed stdout".to_string());
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length:") {
            content_length = value.trim().parse::<usize>().ok();
        }
    }
    let length = content_length.ok_or_else(|| "MCP response has no Content-Length".to_string())?;
    if length > 16 * 1024 * 1024 {
        return Err("MCP response is too large".to_string());
    }
    let mut body = vec![0u8; length];
    reader
        .read_exact(&mut body)
        .map_err(|err| format!("MCP read body: {err}"))?;
    serde_json::from_slice(&body).map_err(|err| format!("MCP response json: {err}"))
}

/// Lazily started MCP servers, keyed by manifest name.
#[derive(Default)]
pub struct McpManager {
    clients: Mutex<HashMap<String, McpClient>>,
}

impl McpManager {
    pub fn global() -> &'static Self {
        static MANAGER: OnceLock<McpManager> = OnceLock::new();
        MANAGER.get_or_init(Self::default)
    }

    fn ensure<'a>(
        &self,
        clients: &'a mut HashMap<String, McpClient>,
        registry: &Registry,
        server: &str,
        net: &crate::server::NetPolicy,
    ) -> Result<&'a mut McpClient, String> {
        if !clients.contains_key(server) {
            let tool = registry
                .find(server)?
                .ok_or_else(|| format!("unknown MCP server: {server}"))?;
            if tool.manifest.transport != "mcp" {
                return Err(format!("tool '{server}' is not an MCP transport"));
            }
            clients.insert(server.to_string(), McpClient::start_with(&tool, net)?);
        }
        clients
            .get_mut(server)
            .ok_or_else(|| format!("MCP server '{server}' unavailable"))
    }

    /// All MCP tool descriptors, namespaced as `mcp.<server>.<tool>`.
    pub fn descriptors(&self, registry: &Registry, net: &crate::server::NetPolicy) -> Vec<Value> {
        self.descriptors_for(registry, net, None)
    }

    /// MCP descriptors for `servers` only (`None` = every installed MCP
    /// server, `Some(empty)` = none). Unrequested servers are never started.
    pub fn descriptors_for(
        &self,
        registry: &Registry,
        net: &crate::server::NetPolicy,
        servers: Option<&[String]>,
    ) -> Vec<Value> {
        let mut result = Vec::new();
        let Ok(tools) = registry.list() else {
            return result;
        };
        let mut clients = self
            .clients
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for tool in tools.iter().filter(|tool| tool.manifest.transport == "mcp") {
            let server = tool.manifest.name.clone();
            if let Some(servers) = servers {
                if !servers.iter().any(|requested| requested == &server) {
                    continue;
                }
            }
            let Ok(client) = self.ensure(&mut clients, registry, &server, net) else {
                continue;
            };
            let items = match client.list_tools() {
                Ok(items) => items,
                Err(_) => {
                    clients.remove(&server);
                    continue;
                }
            };
            for item in items {
                let Some(name) = item.get("name").and_then(Value::as_str) else {
                    continue;
                };
                result.push(json!({
                    "name": format!("mcp.{server}.{name}"),
                    "description": item.get("description").cloned().unwrap_or(Value::Null),
                    "inputSchema": item.get("inputSchema").cloned().unwrap_or_else(|| json!({"type":"object"})),
                    "permissions": {
                        "read": tool.manifest.read.iter().map(|path| path.display().to_string()).collect::<Vec<_>>(),
                        "write": tool.manifest.write.iter().map(|path| path.display().to_string()).collect::<Vec<_>>(),
                        "net": tool.manifest.net,
                    },
                    "requires_approval": true,
                    "mcp_server": server,
                    "mcp_tool": name,
                }));
            }
        }
        result
    }

    /// Call `mcp.<server>.<tool>` through the persistent MCP process.
    pub fn call(
        &self,
        registry: &Registry,
        name: &str,
        arguments: &Value,
        net: &crate::server::NetPolicy,
    ) -> Result<Value, String> {
        let rest = name
            .strip_prefix("mcp.")
            .ok_or_else(|| format!("not an MCP tool: {name}"))?;
        let (server, tool) = rest
            .split_once('.')
            .ok_or_else(|| format!("invalid MCP tool name: {name}"))?;
        let mut clients = self
            .clients
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let first = {
            let client = self.ensure(&mut clients, registry, server, net)?;
            client.call_tool(tool, arguments)
        };
        if first.is_ok() {
            return first;
        }
        // MCP servers are external processes; restart once on transport death.
        clients.remove(server);
        let client = self.ensure(&mut clients, registry, server, net)?;
        client.call_tool(tool, arguments)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_length_roundtrip() {
        let value = json!({"jsonrpc":"2.0","id":1,"result":{"ok":true}});
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &value).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.starts_with("Content-Length: "));
        let mut reader = std::io::Cursor::new(text.into_bytes());
        let decoded = read_frame(&mut reader).unwrap();
        assert_eq!(decoded["result"]["ok"], true);
    }

    #[test]
    fn rejects_missing_length() {
        let mut reader = std::io::Cursor::new(b"Header: x\r\n\r\n{}".to_vec());
        assert!(read_frame(&mut reader).is_err());
    }
}
