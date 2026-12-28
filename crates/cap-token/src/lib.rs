//! HMAC-authenticated capability tokens.
//!
//! The broker mints a token binding agent identity, generation, expiry, and a
//! capability set. Tool/model brokers verify it before executing an effect.
//! Tokens are opaque to agents; possession alone does not widen caps.

use harnessos_agent_core::{Capability, CapabilitySet};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use std::time::{SystemTime, UNIX_EPOCH};

/// Re-exported so brokers (toold, system-agent, …) can inspect a verified
/// token's capabilities without depending on `agent-core` directly.
pub use harnessos_agent_core::{
    Capability as TokenCapability, CapabilitySet as TokenCapabilitySet,
};

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityToken {
    pub agent: String,
    pub generation: u64,
    pub expires_ms: u64,
    pub caps: CapabilitySet,
    /// Optional per-agent skill allowlist. `None` preserves the legacy
    /// behaviour (all skills visible); `Some(["*"])` explicitly allows all;
    /// `Some([])` hides every skill. Skills are instructions only and never
    /// widen the capability set.
    pub skills: Option<Vec<String>>,
}

impl CapabilityToken {
    pub fn new(
        agent: impl Into<String>,
        generation: u64,
        expires_ms: u64,
        caps: CapabilitySet,
    ) -> Result<Self, String> {
        let token = Self {
            agent: agent.into(),
            generation,
            expires_ms,
            caps,
            skills: None,
        };
        token.validate()?;
        Ok(token)
    }

    /// Attach an optional skill allowlist and re-validate the token.
    pub fn with_skills(mut self, skills: Option<Vec<String>>) -> Result<Self, String> {
        self.skills = skills;
        self.validate()?;
        Ok(self)
    }

    pub fn allows_skill(&self, name: &str) -> bool {
        match self.skills.as_deref() {
            None => true,
            Some(list) => list.iter().any(|entry| entry == "*" || entry == name),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.agent.starts_with("a-") || self.generation == 0 {
            return Err("invalid token identity".to_string());
        }
        if self.expires_ms == 0 {
            return Err("token must have an expiry".to_string());
        }
        self.caps.validate().map_err(|err| err.to_string())?;
        if let Some(skills) = &self.skills {
            if skills.len() > 64 {
                return Err("token has too many skills (max 64)".to_string());
            }
            for skill in skills {
                if skill == "*" {
                    continue;
                }
                if skill.is_empty()
                    || skill.len() > 64
                    || !skill
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
                {
                    return Err(format!("invalid skill name '{skill}'"));
                }
            }
        }
        Ok(())
    }

    pub fn to_json(&self) -> Value {
        let mut value = json!({
            "agent": self.agent,
            "generation": self.generation,
            "expires_ms": self.expires_ms,
            "caps": self.caps.to_json()
        });
        if let Some(skills) = &self.skills {
            value["skills"] = json!(skills);
        }
        value
    }

    pub fn from_json(value: &Value) -> Result<Self, String> {
        let object = value
            .as_object()
            .ok_or_else(|| "token payload must be an object".to_string())?;
        let token = Self {
            agent: object
                .get("agent")
                .and_then(Value::as_str)
                .ok_or_else(|| "token missing agent".to_string())?
                .to_string(),
            generation: object
                .get("generation")
                .and_then(Value::as_u64)
                .ok_or_else(|| "token missing generation".to_string())?,
            expires_ms: object
                .get("expires_ms")
                .and_then(Value::as_u64)
                .ok_or_else(|| "token missing expires_ms".to_string())?,
            caps: CapabilitySet::from_json(
                object
                    .get("caps")
                    .ok_or_else(|| "token missing caps".to_string())?,
            )
            .map_err(|err| err.to_string())?,
            skills: match object.get("skills") {
                None | Some(Value::Null) => None,
                Some(Value::Array(items)) => {
                    let mut list = Vec::new();
                    for item in items {
                        list.push(
                            item.as_str()
                                .ok_or_else(|| "token skills must be strings".to_string())?
                                .to_string(),
                        );
                    }
                    Some(list)
                }
                Some(_) => return Err("token skills must be an array".to_string()),
            },
        };
        token.validate()?;
        Ok(token)
    }

    pub fn has_tool(&self, name: &str) -> bool {
        self.caps.as_slice().iter().any(|cap| match cap {
            Capability::Tool { name: tool } => harnessos_toolhub::tool_grant_matches(tool, name),
            _ => false,
        })
    }

    pub fn is_expired(&self, now_ms: u64) -> bool {
        now_ms >= self.expires_ms
    }
}

pub fn mint(key: &[u8], token: &CapabilityToken) -> Result<String, String> {
    token.validate()?;
    let payload =
        serde_json::to_vec(&token.to_json()).map_err(|err| format!("serialize token: {err}"))?;
    let mut mac = HmacSha256::new_from_slice(key).map_err(|err| format!("hmac key: {err}"))?;
    mac.update(&payload);
    let signature = mac.finalize().into_bytes();
    Ok(format!("{}.{}", hex(&payload), hex(&signature)))
}

pub fn verify(key: &[u8], token: &str, now_ms: u64) -> Result<CapabilityToken, String> {
    let (payload_hex, signature_hex) = token
        .split_once('.')
        .ok_or_else(|| "malformed token".to_string())?;
    let payload = unhex(payload_hex)?;
    let signature = unhex(signature_hex)?;
    let mut mac = HmacSha256::new_from_slice(key).map_err(|err| format!("hmac key: {err}"))?;
    mac.update(&payload);
    mac.verify_slice(&signature)
        .map_err(|_| "bad token signature".to_string())?;
    let value: Value =
        serde_json::from_slice(&payload).map_err(|err| format!("token json: {err}"))?;
    let parsed = CapabilityToken::from_json(&value)?;
    if parsed.is_expired(now_ms) {
        return Err("token expired".to_string());
    }
    Ok(parsed)
}

pub fn read_key(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let key = std::fs::read(path).map_err(|err| format!("read {}: {err}", path.display()))?;
    if key.len() != 32 {
        return Err(format!("cap key {} must be 32 bytes", path.display()));
    }
    Ok(key)
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn unhex(text: &str) -> Result<Vec<u8>, String> {
    if text.len() % 2 != 0 {
        return Err("odd hex length".to_string());
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    let bytes = text.as_bytes();
    for pair in bytes.chunks(2) {
        let high = hex_nibble(pair[0])?;
        let low = hex_nibble(pair[1])?;
        out.push((high << 4) | low);
    }
    Ok(out)
}

fn hex_nibble(byte: u8) -> Result<u8, String> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err("bad hex".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use harnessos_agent_core::{Capability, PathRights};

    fn caps() -> CapabilitySet {
        CapabilitySet::new(vec![
            Capability::Tool {
                name: "fs.read".to_string(),
            },
            Capability::Path {
                path: "/work".to_string(),
                rights: PathRights::READ,
            },
        ])
    }

    #[test]
    fn mint_verify_roundtrip() {
        let key = [7u8; 32];
        let token = CapabilityToken::new("a-worker-1", 1, now_ms() + 60_000, caps()).unwrap();
        let encoded = mint(&key, &token).unwrap();
        assert_eq!(verify(&key, &encoded, now_ms()).unwrap(), token);
        assert!(token.has_tool("fs.read"));
        assert!(!token.has_tool("bash"));
    }

    #[test]
    fn skill_allowlist_defaults_all_and_filters_explicit_lists() {
        let base = CapabilityToken::new("a-test", 1, now_ms() + 60_000, caps()).unwrap();
        assert!(base.allows_skill("anything"));
        let restricted = base
            .clone()
            .with_skills(Some(vec!["harnessos-basics".to_string()]))
            .unwrap();
        assert!(restricted.allows_skill("harnessos-basics"));
        assert!(!restricted.allows_skill("harnessos-app-manager"));
        let all = base
            .clone()
            .with_skills(Some(vec!["*".to_string()]))
            .unwrap();
        assert!(all.allows_skill("anything"));
        let none = base.clone().with_skills(Some(Vec::new())).unwrap();
        assert!(!none.allows_skill("anything"));
        let key = [7u8; 32];
        let encoded = mint(&key, &restricted).unwrap();
        assert_eq!(verify(&key, &encoded, now_ms()).unwrap(), restricted);
        assert!(base
            .with_skills(Some(vec!["bad/skill".to_string()]))
            .is_err());
    }

    #[test]
    fn mcp_wildcard_matches_namespace_only() {
        let key = [7u8; 32];
        let caps = CapabilitySet::new(vec![Capability::Tool {
            name: "mcp.*".to_string(),
        }]);
        let token = CapabilityToken::new("a-worker-1", 1, now_ms() + 60_000, caps).unwrap();
        assert!(token.has_tool("mcp.echo.echo"));
        assert!(!token.has_tool("mcp"));
        assert!(!token.has_tool("fs.read"));
        let _ = mint(&key, &token);
    }

    #[test]
    fn mcp_server_and_tool_grants_match_granularly() {
        let server = CapabilityToken::new(
            "a-worker-1",
            1,
            now_ms() + 60_000,
            CapabilitySet::new(vec![Capability::Tool {
                name: "mcp.echo.*".to_string(),
            }]),
        )
        .unwrap();
        assert!(server.has_tool("mcp.echo.echo"));
        assert!(server.has_tool("mcp.echo.other"));
        assert!(!server.has_tool("mcp.other.echo"));
        let tool = CapabilityToken::new(
            "a-worker-1",
            1,
            now_ms() + 60_000,
            CapabilitySet::new(vec![Capability::Tool {
                name: "mcp.echo.echo".to_string(),
            }]),
        )
        .unwrap();
        assert!(tool.has_tool("mcp.echo.echo"));
        assert!(!tool.has_tool("mcp.echo.other"));
        let alias = CapabilityToken::new(
            "a-worker-1",
            1,
            now_ms() + 60_000,
            CapabilitySet::new(vec![Capability::Tool {
                name: "mcp.echo".to_string(),
            }]),
        )
        .unwrap();
        assert!(alias.has_tool("mcp.echo.echo"));
        assert!(!alias.has_tool("mcp.other.echo"));
    }

    #[test]
    fn signature_and_expiry_are_enforced() {
        let key = [7u8; 32];
        let token = CapabilityToken::new("a-worker-1", 1, now_ms() + 60_000, caps()).unwrap();
        let encoded = mint(&key, &token).unwrap();
        let mut tampered = encoded.clone();
        tampered.pop();
        assert!(verify(&key, &tampered, now_ms()).is_err());
        assert!(verify(&key, &encoded, now_ms() + 61_000).is_err());
    }
}
