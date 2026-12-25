//! Capability contracts for the agent kernel.
//!
//! A capability is a *right to a specific effect*. The registry mints them,
//! children may only attenuate them, and the broker revokes them by epoch.
//! This module intentionally models attenuation as data: `is_subset_of` is a
//! security invariant and is unit-tested here, before any broker exists.

use crate::error::{invalid, Result};
use crate::ids::{AgentId, Digest};
use crate::state::{ensure_known, get_bool, get_str, get_u32};
use serde_json::{json, Value};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathRights {
    pub read: bool,
    pub write: bool,
    pub execute: bool,
}

impl PathRights {
    pub const NONE: Self = Self {
        read: false,
        write: false,
        execute: false,
    };
    pub const READ: Self = Self {
        read: true,
        write: false,
        execute: false,
    };
    pub const READ_WRITE: Self = Self {
        read: true,
        write: true,
        execute: false,
    };
    pub const READ_EXECUTE: Self = Self {
        read: true,
        write: false,
        execute: true,
    };

    pub const fn is_empty(self) -> bool {
        !self.read && !self.write && !self.execute
    }

    pub const fn is_subset_of(self, parent: Self) -> bool {
        (!self.read || parent.read)
            && (!self.write || parent.write)
            && (!self.execute || parent.execute)
    }

    pub fn to_json(self) -> Value {
        json!({
            "read": self.read,
            "write": self.write,
            "execute": self.execute
        })
    }

    pub fn from_json(value: &Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| invalid("path rights must be an object"))?;
        ensure_known(object, &["read", "write", "execute"])?;
        let rights = Self {
            read: get_bool(object, "read")?,
            write: get_bool(object, "write")?,
            execute: get_bool(object, "execute")?,
        };
        if rights.is_empty() {
            return Err(invalid("path rights must grant at least one right"));
        }
        Ok(rights)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetProto {
    Tcp,
    Udp,
}

impl NetProto {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::Udp => "udp",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "tcp" => Ok(Self::Tcp),
            "udp" => Ok(Self::Udp),
            other => Err(invalid(format!("unknown network protocol '{other}'"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Capability {
    Path {
        path: String,
        rights: PathRights,
    },
    Net {
        host: String,
        port: u16,
        proto: NetProto,
    },
    Tool {
        name: String,
    },
    Model {
        profile: String,
        max_tokens: u32,
    },
    Ipc {
        peer: AgentId,
    },
    Spawn {
        manifest_digest: Digest,
    },
    State {
        namespace: String,
    },
    Secret {
        scope: String,
    },
    /// Privilege held only by the built-in app-manager: lets `agent.define`
    /// grant an app tools from the curated catalog without the manager
    /// itself holding them. Never grantable through a draft.
    ManageApps,
}

impl Capability {
    pub fn validate(&self) -> Result<()> {
        match self {
            Self::Path { path, rights } => {
                validate_path(path)?;
                if rights.is_empty() {
                    return Err(invalid("path capability has empty rights"));
                }
            }
            Self::Net { host, port, .. } => {
                if host.trim().is_empty() || host.contains(char::is_whitespace) {
                    return Err(invalid("net capability has an invalid host"));
                }
                // `*` with port 0 is the explicit "all hosts and ports"
                // grant. A literal host still needs a concrete port.
                if host == "*" {
                    if *port != 0 {
                        return Err(invalid(
                            "net wildcard capability must use port 0 (all ports)",
                        ));
                    }
                } else if *port == 0 {
                    return Err(invalid("net capability port must be > 0"));
                }
            }
            Self::Tool { name } => validate_name("tool", name)?,
            Self::Model {
                profile,
                max_tokens,
            } => {
                validate_name("model profile", profile)?;
                if *max_tokens == 0 {
                    return Err(invalid("model capability max_tokens must be > 0"));
                }
            }
            Self::Ipc { peer } => {
                if peer.as_str().is_empty() {
                    return Err(invalid("ipc capability has an empty peer"));
                }
            }
            Self::Spawn { manifest_digest } => {
                if manifest_digest.as_str().is_empty() {
                    return Err(invalid("spawn capability has an empty digest"));
                }
            }
            Self::State { namespace } => validate_name("state namespace", namespace)?,
            Self::Secret { scope } => validate_name("secret scope", scope)?,
            Self::ManageApps => {}
        }
        Ok(())
    }

    /// True when `self` is no broader than `parent`.
    pub fn covered_by(&self, parent: &Self) -> bool {
        match (self, parent) {
            (
                Self::Path { path, rights },
                Self::Path {
                    path: parent_path,
                    rights: parent_rights,
                },
            ) => path_is_under(path, parent_path) && rights.is_subset_of(*parent_rights),
            (
                Self::Net { host, port, proto },
                Self::Net {
                    host: parent_host,
                    port: parent_port,
                    proto: parent_proto,
                },
            ) => {
                (parent_host == "*" && *parent_port == 0)
                    || (host == parent_host && port == parent_port && proto == parent_proto)
            }
            (Self::Tool { name }, Self::Tool { name: parent_name }) => {
                harnessos_toolhub::tool_grant_covers(parent_name, name)
            }
            (
                Self::Model {
                    profile,
                    max_tokens,
                },
                Self::Model {
                    profile: parent_profile,
                    max_tokens: parent_max_tokens,
                },
            ) => profile == parent_profile && max_tokens <= parent_max_tokens,
            (Self::Ipc { peer }, Self::Ipc { peer: parent_peer }) => peer == parent_peer,
            (
                Self::Spawn { manifest_digest },
                Self::Spawn {
                    manifest_digest: parent_digest,
                },
            ) => manifest_digest == parent_digest,
            (
                Self::State { namespace },
                Self::State {
                    namespace: parent_namespace,
                },
            ) => namespace == parent_namespace,
            (
                Self::Secret { scope },
                Self::Secret {
                    scope: parent_scope,
                },
            ) => scope == parent_scope,
            (Self::ManageApps, Self::ManageApps) => true,
            _ => false,
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            Self::Path { path, rights } => json!({
                "type": "path",
                "path": path,
                "rights": rights.to_json()
            }),
            Self::Net { host, port, proto } => json!({
                "type": "net",
                "host": host,
                "port": port,
                "proto": proto.as_str()
            }),
            Self::Tool { name } => json!({ "type": "tool", "name": name }),
            Self::Model {
                profile,
                max_tokens,
            } => json!({
                "type": "model",
                "profile": profile,
                "max_tokens": max_tokens
            }),
            Self::Ipc { peer } => json!({ "type": "ipc", "peer": peer.as_str() }),
            Self::Spawn { manifest_digest } => json!({
                "type": "spawn",
                "manifest_digest": manifest_digest.as_str()
            }),
            Self::State { namespace } => json!({ "type": "state", "namespace": namespace }),
            Self::Secret { scope } => json!({ "type": "secret", "scope": scope }),
            Self::ManageApps => json!({ "type": "manage_apps" }),
        }
    }

    pub fn from_json(value: &Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| invalid("capability must be an object"))?;
        let kind = get_str(object, "type")?;
        let capability = match kind {
            "path" => {
                ensure_known(object, &["type", "path", "rights"])?;
                Self::Path {
                    path: get_str(object, "path")?.to_string(),
                    rights: PathRights::from_json(
                        object
                            .get("rights")
                            .ok_or_else(|| invalid("path capability missing rights"))?,
                    )?,
                }
            }
            "net" => {
                ensure_known(object, &["type", "host", "port", "proto"])?;
                Self::Net {
                    host: get_str(object, "host")?.to_string(),
                    port: u16::try_from(get_u32(object, "port")?)
                        .map_err(|_| invalid("net capability port does not fit u16"))?,
                    proto: NetProto::parse(get_str(object, "proto")?)?,
                }
            }
            "tool" => {
                ensure_known(object, &["type", "name"])?;
                Self::Tool {
                    name: get_str(object, "name")?.to_string(),
                }
            }
            "model" => {
                ensure_known(object, &["type", "profile", "max_tokens"])?;
                Self::Model {
                    profile: get_str(object, "profile")?.to_string(),
                    max_tokens: get_u32(object, "max_tokens")?,
                }
            }
            "ipc" => {
                ensure_known(object, &["type", "peer"])?;
                Self::Ipc {
                    peer: AgentId::parse(get_str(object, "peer")?)?,
                }
            }
            "spawn" => {
                ensure_known(object, &["type", "manifest_digest"])?;
                Self::Spawn {
                    manifest_digest: Digest::parse(get_str(object, "manifest_digest")?)?,
                }
            }
            "state" => {
                ensure_known(object, &["type", "namespace"])?;
                Self::State {
                    namespace: get_str(object, "namespace")?.to_string(),
                }
            }
            "secret" => {
                ensure_known(object, &["type", "scope"])?;
                Self::Secret {
                    scope: get_str(object, "scope")?.to_string(),
                }
            }
            "manage_apps" => {
                ensure_known(object, &["type"])?;
                Self::ManageApps
            }
            other => return Err(invalid(format!("unknown capability type '{other}'"))),
        };
        capability.validate()?;
        Ok(capability)
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_json().to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CapabilitySet {
    capabilities: Vec<Capability>,
}

impl CapabilitySet {
    pub fn new(capabilities: Vec<Capability>) -> Self {
        Self { capabilities }
    }

    pub fn empty() -> Self {
        Self::default()
    }

    pub fn as_slice(&self) -> &[Capability] {
        &self.capabilities
    }

    pub fn is_empty(&self) -> bool {
        self.capabilities.is_empty()
    }

    pub fn validate(&self) -> Result<()> {
        for (index, capability) in self.capabilities.iter().enumerate() {
            capability.validate()?;
            if self.capabilities[..index].contains(capability) {
                return Err(invalid(format!("duplicate capability at index {index}")));
            }
        }
        Ok(())
    }

    pub fn contains(&self, capability: &Capability) -> bool {
        self.capabilities.contains(capability)
    }

    /// Security invariant: every child capability must be covered by a parent.
    pub fn is_subset_of(&self, parent: &Self) -> bool {
        self.capabilities.iter().all(|child| {
            parent
                .capabilities
                .iter()
                .any(|parent_cap| child.covered_by(parent_cap))
        })
    }

    pub fn to_json(&self) -> Value {
        Value::Array(self.capabilities.iter().map(Capability::to_json).collect())
    }

    pub fn from_json(value: &Value) -> Result<Self> {
        let array = value
            .as_array()
            .ok_or_else(|| invalid("capabilities must be an array"))?;
        let capabilities = array
            .iter()
            .map(Capability::from_json)
            .collect::<Result<Vec<_>>>()?;
        let set = Self::new(capabilities);
        set.validate()?;
        Ok(set)
    }
}

fn validate_path(path: &str) -> Result<()> {
    if !path.starts_with('/') {
        return Err(invalid(format!(
            "path capability '{path}' must be absolute"
        )));
    }
    if path.len() > 1 && path.ends_with('/') {
        return Err(invalid(format!(
            "path capability '{path}' has a trailing slash"
        )));
    }
    if path.split('/').any(|part| part == ".." || part == ".") {
        return Err(invalid(format!(
            "path capability '{path}' contains . or .."
        )));
    }
    Ok(())
}

fn validate_name(kind: &str, value: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(invalid(format!("{kind} must not be empty")));
    }
    if value.contains(char::is_whitespace) {
        return Err(invalid(format!("{kind} must not contain whitespace")));
    }
    Ok(())
}

/// True if `child` is the same as, or below, `parent`.
fn path_is_under(child: &str, parent: &str) -> bool {
    if child == parent {
        return true;
    }
    if parent == "/" {
        return child.starts_with('/');
    }
    child
        .strip_prefix(parent)
        .map(|rest| rest.starts_with('/'))
        .unwrap_or(false)
}

/// Convenience for constructing a manifest object in tests and callers.
pub fn manifest_capabilities_json(set: &CapabilitySet) -> Value {
    json!({ "capabilities": set.to_json() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest() -> Digest {
        Digest::zero()
    }

    #[test]
    fn path_attenuation_is_correct() {
        let parent = Capability::Path {
            path: "/work".to_string(),
            rights: PathRights::READ_WRITE,
        };
        let child_read = Capability::Path {
            path: "/work/project".to_string(),
            rights: PathRights::READ,
        };
        let child_write = Capability::Path {
            path: "/work/project".to_string(),
            rights: PathRights::READ_WRITE,
        };
        assert!(child_read.covered_by(&parent));
        assert!(child_write.covered_by(&parent));
        let parent_read = Capability::Path {
            path: "/work".to_string(),
            rights: PathRights::READ,
        };
        assert!(!child_write.covered_by(&parent_read));
        let sibling = Capability::Path {
            path: "/workspace".to_string(),
            rights: PathRights::READ,
        };
        assert!(!sibling.covered_by(&parent));
    }

    #[test]
    fn model_attenuation_narrows_tokens() {
        let parent = Capability::Model {
            profile: "local".to_string(),
            max_tokens: 8192,
        };
        let child = Capability::Model {
            profile: "local".to_string(),
            max_tokens: 4096,
        };
        let too_big = Capability::Model {
            profile: "local".to_string(),
            max_tokens: 16384,
        };
        assert!(child.covered_by(&parent));
        assert!(!too_big.covered_by(&parent));
    }

    #[test]
    fn set_subset_requires_every_child_cap() {
        let parent = CapabilitySet::new(vec![Capability::Tool {
            name: "fs.read".to_string(),
        }]);
        let child = CapabilitySet::new(vec![Capability::Tool {
            name: "fs.read".to_string(),
        }]);
        assert!(child.is_subset_of(&parent));
        let extra = CapabilitySet::new(vec![Capability::Tool {
            name: "bash".to_string(),
        }]);
        assert!(!extra.is_subset_of(&parent));
    }

    #[test]
    fn tool_grants_attenuate_with_patterns() {
        let parent = Capability::Tool {
            name: "mcp.echo.*".to_string(),
        };
        let child_tool = Capability::Tool {
            name: "mcp.echo.echo".to_string(),
        };
        let child_server = Capability::Tool {
            name: "mcp.echo.*".to_string(),
        };
        let child_all = Capability::Tool {
            name: "mcp.*".to_string(),
        };
        assert!(child_tool.covered_by(&parent));
        assert!(child_server.covered_by(&parent));
        assert!(!child_all.covered_by(&parent));
        let all = Capability::Tool {
            name: "mcp.*".to_string(),
        };
        assert!(child_server.covered_by(&all));
        assert!(child_all.covered_by(&all));
        let parent_alias = Capability::Tool {
            name: "mcp.echo".to_string(),
        };
        assert!(child_tool.covered_by(&parent_alias));
    }

    #[test]
    fn capability_json_roundtrip() {
        let caps = CapabilitySet::new(vec![
            Capability::Path {
                path: "/work".to_string(),
                rights: PathRights::READ_WRITE,
            },
            Capability::Net {
                host: "api.deepseek.com".to_string(),
                port: 443,
                proto: NetProto::Tcp,
            },
            Capability::Tool {
                name: "bash".to_string(),
            },
            Capability::Model {
                profile: "local-small".to_string(),
                max_tokens: 8192,
            },
            Capability::Ipc {
                peer: AgentId::parse("a-netd").unwrap(),
            },
            Capability::Spawn {
                manifest_digest: digest(),
            },
            Capability::State {
                namespace: "agent".to_string(),
            },
            Capability::Secret {
                scope: "llm".to_string(),
            },
            Capability::ManageApps,
        ]);
        let json = caps.to_json();
        let parsed = CapabilitySet::from_json(&json).unwrap();
        assert_eq!(parsed, caps);
    }

    #[test]
    fn wildcard_net_capability_covers_all_hosts_and_ports() {
        let all = Capability::Net {
            host: "*".to_string(),
            port: 0,
            proto: NetProto::Tcp,
        };
        let specific = Capability::Net {
            host: "static.rust-lang.org".to_string(),
            port: 443,
            proto: NetProto::Tcp,
        };
        all.validate().unwrap();
        specific.validate().unwrap();
        assert!(specific.covered_by(&all));
        assert!(!all.covered_by(&specific));
        assert!(Capability::Net {
            host: "*".to_string(),
            port: 443,
            proto: NetProto::Tcp,
        }
        .validate()
        .is_err());
        assert!(Capability::Net {
            host: "example.com".to_string(),
            port: 0,
            proto: NetProto::Tcp,
        }
        .validate()
        .is_err());
    }

    #[test]
    fn rejects_bad_capabilities() {
        assert!(Capability::from_json(&json!({
            "type": "path", "path": "relative", "rights": {"read": true, "write": false, "execute": false}
        }))
        .is_err());
        assert!(Capability::from_json(&json!({
            "type": "path", "path": "/work/../etc", "rights": {"read": true, "write": false, "execute": false}
        }))
        .is_err());
        assert!(CapabilitySet::from_json(&json!([
            {"type":"tool","name":"calc"},
            {"type":"tool","name":"calc"}
        ]))
        .is_err());
    }
}
