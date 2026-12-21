//! Stable identities used by the agent kernel contracts.
//!
//! IDs are validated at the boundary: a runtime cannot self-declare an
//! arbitrary value as an `AgentId`, and a digest must be a full SHA-256.

use crate::error::{invalid, Result};
use std::fmt;
use std::str::FromStr;

fn validate_slug(value: &str, prefix: &str) -> Result<()> {
    let Some(rest) = value.strip_prefix(prefix) else {
        return Err(invalid(format!("expected prefix '{prefix}' in '{value}'")));
    };
    if rest.is_empty() || rest.len() > 63 {
        return Err(invalid(format!("bad id length in '{value}'")));
    }
    if !rest
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(invalid(format!(
            "'{value}' may contain only lowercase ASCII, digits, and '-'"
        )));
    }
    if rest.starts_with('-') || rest.ends_with('-') {
        return Err(invalid(format!("'{value}' must not start/end with '-'")));
    }
    Ok(())
}

/// Stable agent identity. Format: `a-<slug>`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AgentId(String);

impl AgentId {
    pub fn parse(value: impl Into<String>) -> Result<Self> {
        let value = value.into();
        validate_slug(&value, "a-")?;
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AgentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for AgentId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl FromStr for AgentId {
    type Err = crate::error::AgentCoreError;

    fn from_str(value: &str) -> Result<Self> {
        Self::parse(value)
    }
}

/// Monotonic agent generation. Incremented on every restart/fork.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Generation(u64);

impl Generation {
    pub const FIRST: Self = Self(1);

    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u64 {
        self.0
    }

    pub fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

impl fmt::Display for Generation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Content digest. Format: `sha256:<64 lowercase hex>`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Digest(String);

impl Digest {
    pub fn parse(value: impl Into<String>) -> Result<Self> {
        let value = value.into();
        let Some(hex) = value.strip_prefix("sha256:") else {
            return Err(invalid(format!(
                "digest '{value}' must start with 'sha256:'"
            )));
        };
        if hex.len() != 64 {
            return Err(invalid(format!(
                "digest '{value}' must contain exactly 64 hex characters"
            )));
        }
        if !hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(invalid(format!(
                "digest '{value}' must use lowercase hexadecimal"
            )));
        }
        Ok(Self(format!("sha256:{hex}")))
    }

    /// Test/helper constructor for an all-zero digest. Not for production data.
    pub fn zero() -> Self {
        Self(format!("sha256:{}", "0".repeat(64)))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for Digest {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl FromStr for Digest {
    type Err = crate::error::AgentCoreError;

    fn from_str(value: &str) -> Result<Self> {
        Self::parse(value)
    }
}

/// Context address-space identity. Format: `ctx-<slug>`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContextId(String);

impl ContextId {
    pub fn parse(value: impl Into<String>) -> Result<Self> {
        let value = value.into();
        validate_slug(&value, "ctx-")?;
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ContextId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for ContextId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl FromStr for ContextId {
    type Err = crate::error::AgentCoreError;

    fn from_str(value: &str) -> Result<Self> {
        Self::parse(value)
    }
}

/// Causal trace identity. Format: `t-<slug>`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TraceId(String);

impl TraceId {
    pub fn parse(value: impl Into<String>) -> Result<Self> {
        let value = value.into();
        validate_slug(&value, "t-")?;
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TraceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for TraceId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl FromStr for TraceId {
    type Err = crate::error::AgentCoreError;

    fn from_str(value: &str) -> Result<Self> {
        Self::parse(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ids() {
        assert_eq!(AgentId::parse("a-123").unwrap().as_str(), "a-123");
        assert_eq!(ContextId::parse("ctx-abc").unwrap().as_str(), "ctx-abc");
        assert_eq!(TraceId::parse("t-abc").unwrap().as_str(), "t-abc");
    }

    #[test]
    fn rejects_bad_ids() {
        assert!(AgentId::parse("agent").is_err());
        assert!(AgentId::parse("a-").is_err());
        assert!(AgentId::parse("a-ABC").is_err());
        assert!(AgentId::parse("a--x").is_err());
        assert!(AgentId::parse("a-x_1").is_err());
    }

    #[test]
    fn parses_and_normalizes_digest() {
        let hex = "A".repeat(64);
        assert!(Digest::parse(format!("sha256:{hex}")).is_err());
        let digest = Digest::parse(format!("sha256:{}", "a".repeat(64))).unwrap();
        assert_eq!(digest.as_str(), format!("sha256:{}", "a".repeat(64)));
        assert_eq!(
            Digest::zero().as_str(),
            format!("sha256:{}", "0".repeat(64))
        );
    }

    #[test]
    fn generation_advances() {
        assert_eq!(Generation::FIRST.get(), 1);
        assert_eq!(Generation::FIRST.next().get(), 2);
        assert_eq!(Generation::new(u64::MAX).next().get(), u64::MAX);
    }
}
