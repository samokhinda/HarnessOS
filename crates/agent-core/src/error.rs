//! Errors for the agent-core contracts.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentCoreError {
    /// Invalid identity, digest, capability, manifest, or JSON shape.
    Invalid(String),
}

impl fmt::Display for AgentCoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) => write!(f, "invalid agent contract: {message}"),
        }
    }
}

impl std::error::Error for AgentCoreError {}

pub type Result<T> = std::result::Result<T, AgentCoreError>;

pub(crate) fn invalid(message: impl Into<String>) -> AgentCoreError {
    AgentCoreError::Invalid(message.into())
}
