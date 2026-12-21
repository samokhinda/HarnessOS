//! Lifecycle, trust, restart, resource, and model policy contracts.

use crate::error::{invalid, Result};
use serde_json::{json, Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AgentKind {
    System,
    App,
    Tool,
    Guardian,
}

impl AgentKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::App => "app",
            Self::Tool => "tool",
            Self::Guardian => "guardian",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "system" => Ok(Self::System),
            "app" => Ok(Self::App),
            "tool" => Ok(Self::Tool),
            "guardian" => Ok(Self::Guardian),
            other => Err(invalid(format!("unknown agent kind '{other}'"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TrustTier {
    T0,
    T1,
    T2,
    T3,
    T4,
}

impl TrustTier {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::T0 => "T0",
            Self::T1 => "T1",
            Self::T2 => "T2",
            Self::T3 => "T3",
            Self::T4 => "T4",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "T0" | "t0" => Ok(Self::T0),
            "T1" | "t1" => Ok(Self::T1),
            "T2" | "t2" => Ok(Self::T2),
            "T3" | "t3" => Ok(Self::T3),
            "T4" | "t4" => Ok(Self::T4),
            other => Err(invalid(format!("unknown trust tier '{other}'"))),
        }
    }

    pub const fn rank(self) -> u8 {
        match self {
            Self::T0 => 0,
            Self::T1 => 1,
            Self::T2 => 2,
            Self::T3 => 3,
            Self::T4 => 4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgentState {
    Created,
    Admitted,
    Ready,
    Running,
    Waiting,
    Suspended,
    Terminated,
    Failed,
}

impl AgentState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Admitted => "admitted",
            Self::Ready => "ready",
            Self::Running => "running",
            Self::Waiting => "waiting",
            Self::Suspended => "suspended",
            Self::Terminated => "terminated",
            Self::Failed => "failed",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "created" => Ok(Self::Created),
            "admitted" => Ok(Self::Admitted),
            "ready" => Ok(Self::Ready),
            "running" => Ok(Self::Running),
            "waiting" => Ok(Self::Waiting),
            "suspended" => Ok(Self::Suspended),
            "terminated" => Ok(Self::Terminated),
            "failed" => Ok(Self::Failed),
            other => Err(invalid(format!("unknown agent state '{other}'"))),
        }
    }

    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Terminated | Self::Failed)
    }

    /// Allowed lifecycle transitions. `Failed -> Ready` is a supervised restart
    /// and must create a new generation at the registry boundary.
    pub const fn can_transition_to(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Created, Self::Admitted)
                | (Self::Created, Self::Failed)
                | (Self::Admitted, Self::Ready)
                | (Self::Admitted, Self::Failed)
                | (Self::Ready, Self::Running)
                | (Self::Ready, Self::Suspended)
                | (Self::Ready, Self::Terminated)
                | (Self::Ready, Self::Failed)
                | (Self::Running, Self::Waiting)
                | (Self::Running, Self::Suspended)
                | (Self::Running, Self::Terminated)
                | (Self::Running, Self::Failed)
                | (Self::Waiting, Self::Running)
                | (Self::Waiting, Self::Suspended)
                | (Self::Waiting, Self::Failed)
                | (Self::Suspended, Self::Ready)
                | (Self::Suspended, Self::Terminated)
                | (Self::Suspended, Self::Failed)
                | (Self::Failed, Self::Ready)
                | (Self::Failed, Self::Terminated)
        )
    }

    pub fn validate_transition(self, next: Self) -> Result<()> {
        if self.can_transition_to(next) {
            Ok(())
        } else {
            Err(invalid(format!(
                "illegal agent transition {} -> {}",
                self.as_str(),
                next.as_str()
            )))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartPolicy {
    Never,
    Once,
    NTimes { max_restarts: u32 },
    Exponential { max_restarts: u32, base_ms: u64 },
}

impl RestartPolicy {
    pub fn validate(&self) -> Result<()> {
        match self {
            Self::Never | Self::Once => Ok(()),
            Self::NTimes { max_restarts } if *max_restarts > 0 => Ok(()),
            Self::NTimes { .. } => Err(invalid("max_restarts must be > 0")),
            Self::Exponential {
                max_restarts,
                base_ms,
            } if *max_restarts > 0 && *base_ms > 0 => Ok(()),
            Self::Exponential { .. } => Err(invalid("max_restarts and base_ms must be > 0")),
        }
    }

    pub fn to_json(self) -> Value {
        match self {
            Self::Never => json!({ "kind": "never" }),
            Self::Once => json!({ "kind": "once" }),
            Self::NTimes { max_restarts } => {
                json!({ "kind": "n_times", "max_restarts": max_restarts })
            }
            Self::Exponential {
                max_restarts,
                base_ms,
            } => json!({
                "kind": "exponential",
                "max_restarts": max_restarts,
                "base_ms": base_ms
            }),
        }
    }

    pub fn from_json(value: &Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| invalid("restart policy must be an object"))?;
        ensure_known(object, &["kind", "max_restarts", "base_ms"])?;
        let kind = object
            .get("kind")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("restart policy missing kind"))?;
        let policy = match kind {
            "never" => Self::Never,
            "once" => Self::Once,
            "n_times" => Self::NTimes {
                max_restarts: get_u32(object, "max_restarts")?,
            },
            "exponential" => Self::Exponential {
                max_restarts: get_u32(object, "max_restarts")?,
                base_ms: get_u64(object, "base_ms")?,
            },
            other => return Err(invalid(format!("unknown restart policy '{other}'"))),
        };
        policy.validate()?;
        Ok(policy)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceLimits {
    pub cpu_ms: u64,
    pub mem_mb: u64,
    pub pids: u32,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub wall_ms: u64,
    pub tool_calls: u64,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            cpu_ms: 120_000,
            mem_mb: 512,
            pids: 64,
            tokens_in: 200_000,
            tokens_out: 20_000,
            wall_ms: 600_000,
            tool_calls: 50,
        }
    }
}

impl ResourceLimits {
    pub fn validate(&self) -> Result<()> {
        if self.cpu_ms == 0
            || self.mem_mb == 0
            || self.pids == 0
            || self.tokens_in == 0
            || self.tokens_out == 0
            || self.wall_ms == 0
        {
            return Err(invalid("resource limits must be non-zero"));
        }
        Ok(())
    }

    pub fn to_json(self) -> Value {
        json!({
            "cpu_ms": self.cpu_ms,
            "mem_mb": self.mem_mb,
            "pids": self.pids,
            "tokens_in": self.tokens_in,
            "tokens_out": self.tokens_out,
            "wall_ms": self.wall_ms,
            "tool_calls": self.tool_calls
        })
    }

    pub fn from_json(value: &Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| invalid("resources must be an object"))?;
        ensure_known(
            object,
            &[
                "cpu_ms",
                "mem_mb",
                "pids",
                "tokens_in",
                "tokens_out",
                "wall_ms",
                "tool_calls",
            ],
        )?;
        let limits = Self {
            cpu_ms: get_u64(object, "cpu_ms")?,
            mem_mb: get_u64(object, "mem_mb")?,
            pids: get_u32(object, "pids")?,
            tokens_in: get_u64(object, "tokens_in")?,
            tokens_out: get_u64(object, "tokens_out")?,
            wall_ms: get_u64(object, "wall_ms")?,
            tool_calls: get_u64(object, "tool_calls")?,
        };
        limits.validate()?;
        Ok(limits)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelMode {
    None,
    Local,
    Cloud,
    Auto,
}

impl ModelMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Local => "local",
            Self::Cloud => "cloud",
            Self::Auto => "auto",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "none" => Ok(Self::None),
            "local" => Ok(Self::Local),
            "cloud" => Ok(Self::Cloud),
            "auto" => Ok(Self::Auto),
            other => Err(invalid(format!("unknown model mode '{other}'"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelPolicy {
    pub mode: ModelMode,
    pub profile: Option<String>,
    pub max_tokens: u32,
}

impl ModelPolicy {
    pub fn validate(&self) -> Result<()> {
        if self.mode == ModelMode::None {
            if self.profile.is_some() {
                return Err(invalid("model mode none cannot have a profile"));
            }
            return Ok(());
        }
        if self
            .profile
            .as_deref()
            .map(str::trim)
            .unwrap_or_default()
            .is_empty()
        {
            return Err(invalid("model profile is required"));
        }
        if self.max_tokens == 0 {
            return Err(invalid("model max_tokens must be > 0"));
        }
        Ok(())
    }

    pub fn to_json(&self) -> Value {
        json!({
            "mode": self.mode.as_str(),
            "profile": self.profile,
            "max_tokens": self.max_tokens
        })
    }

    pub fn from_json(value: &Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| invalid("model policy must be an object"))?;
        ensure_known(object, &["mode", "profile", "max_tokens"])?;
        let mode = ModelMode::parse(get_str(object, "mode")?)?;
        let profile = object
            .get("profile")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let max_tokens = object
            .get("max_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;
        let policy = Self {
            mode,
            profile,
            max_tokens,
        };
        policy.validate()?;
        Ok(policy)
    }
}

pub(crate) fn get_str<'a>(object: &'a Map<String, Value>, key: &str) -> Result<&'a str> {
    object
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(format!("missing string field '{key}'")))
}

pub(crate) fn get_u64(object: &Map<String, Value>, key: &str) -> Result<u64> {
    object
        .get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| invalid(format!("missing integer field '{key}'")))
}

pub(crate) fn get_u32(object: &Map<String, Value>, key: &str) -> Result<u32> {
    let value = get_u64(object, key)?;
    u32::try_from(value).map_err(|_| invalid(format!("field '{key}' does not fit u32")))
}

pub(crate) fn get_bool(object: &Map<String, Value>, key: &str) -> Result<bool> {
    object
        .get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| invalid(format!("missing bool field '{key}'")))
}

pub(crate) fn ensure_known(object: &Map<String, Value>, allowed: &[&str]) -> Result<()> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(invalid(format!("unknown field '{key}'")));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_allows_expected_path() {
        let path = [
            AgentState::Created,
            AgentState::Admitted,
            AgentState::Ready,
            AgentState::Running,
            AgentState::Waiting,
            AgentState::Running,
            AgentState::Suspended,
            AgentState::Ready,
            AgentState::Terminated,
        ];
        for pair in path.windows(2) {
            pair[0]
                .validate_transition(pair[1])
                .unwrap_or_else(|err| panic!("{err}"));
        }
    }

    #[test]
    fn lifecycle_rejects_backwards_or_unknown() {
        assert!(AgentState::Running
            .validate_transition(AgentState::Created)
            .is_err());
        assert!(AgentState::Terminated
            .validate_transition(AgentState::Running)
            .is_err());
        assert!(AgentState::Created
            .validate_transition(AgentState::Running)
            .is_err());
    }

    #[test]
    fn restart_policy_json_roundtrip() {
        for policy in [
            RestartPolicy::Never,
            RestartPolicy::Once,
            RestartPolicy::NTimes { max_restarts: 3 },
            RestartPolicy::Exponential {
                max_restarts: 5,
                base_ms: 250,
            },
        ] {
            let parsed = RestartPolicy::from_json(&policy.to_json()).unwrap();
            assert_eq!(parsed, policy);
        }
        assert!(RestartPolicy::from_json(&json!({"kind":"never","max_restarts":0})).is_ok());
        assert!(RestartPolicy::from_json(&json!({"kind":"n_times","max_restarts":0})).is_err());
    }

    #[test]
    fn resources_reject_zero() {
        let limits = ResourceLimits {
            mem_mb: 0,
            ..ResourceLimits::default()
        };
        assert!(limits.validate().is_err());
        assert_eq!(
            ResourceLimits::from_json(&ResourceLimits::default().to_json()).unwrap(),
            ResourceLimits::default()
        );
    }

    #[test]
    fn model_policy_requires_profile() {
        let policy = ModelPolicy {
            mode: ModelMode::Local,
            profile: None,
            max_tokens: 8192,
        };
        assert!(policy.validate().is_err());
        let policy = ModelPolicy {
            mode: ModelMode::None,
            profile: None,
            max_tokens: 0,
        };
        assert!(policy.validate().is_ok());
    }
}
