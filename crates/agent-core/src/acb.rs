//! Agent Control Block (ACB): the kernel-visible description of an agent.
//!
//! The ACB is the analogue of a process control block for agents. It is the
//! authoritative user-space contract until the eBPF shadow map lands in AKL.
//! It deliberately contains no prompt, no secrets, and no model output.

use crate::cap::CapabilitySet;
use crate::error::{invalid, Result};
use crate::ids::{AgentId, ContextId, Digest, Generation, TraceId};
use crate::state::{
    ensure_known, get_str, get_u64, AgentKind, AgentState, ModelPolicy, ResourceLimits,
    RestartPolicy, TrustTier,
};
use serde_json::{json, Map, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentControlBlock {
    pub id: AgentId,
    pub generation: Generation,
    pub cgroup_id: Option<u64>,
    pub pid: Option<u32>,
    pub parent: Option<AgentId>,
    pub kind: AgentKind,
    pub trust: TrustTier,
    pub manifest_digest: Digest,
    pub image_digest: Digest,
    pub caps: CapabilitySet,
    pub resources: ResourceLimits,
    pub context: ContextId,
    pub model: ModelPolicy,
    pub state: AgentState,
    pub restart: RestartPolicy,
    pub trace: TraceId,
}

impl AgentControlBlock {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: AgentId,
        kind: AgentKind,
        trust: TrustTier,
        manifest_digest: Digest,
        image_digest: Digest,
        caps: CapabilitySet,
        context: ContextId,
        model: ModelPolicy,
        trace: TraceId,
    ) -> Result<Self> {
        let block = Self {
            id,
            generation: Generation::FIRST,
            cgroup_id: None,
            pid: None,
            parent: None,
            kind,
            trust,
            manifest_digest,
            image_digest,
            caps,
            resources: ResourceLimits::default(),
            context,
            model,
            state: AgentState::Created,
            restart: RestartPolicy::Never,
            trace,
        };
        block.validate()?;
        Ok(block)
    }

    pub fn validate(&self) -> Result<()> {
        self.caps.validate()?;
        self.resources.validate()?;
        self.model.validate()?;
        self.restart.validate()?;

        if self.generation.get() == 0 {
            return Err(invalid("generation must be >= 1"));
        }
        if self.parent.as_ref() == Some(&self.id) {
            return Err(invalid("agent cannot be its own parent"));
        }
        if self.cgroup_id == Some(0) {
            return Err(invalid("cgroup_id 0 is reserved"));
        }
        if self.pid == Some(0) {
            return Err(invalid("pid 0 is reserved"));
        }

        match self.state {
            AgentState::Created | AgentState::Admitted => {
                if self.pid.is_some() {
                    return Err(invalid("pid must be empty before ready"));
                }
            }
            AgentState::Ready => {
                if self.cgroup_id.is_none() {
                    return Err(invalid("ready agent requires a cgroup"));
                }
            }
            AgentState::Running | AgentState::Waiting | AgentState::Suspended => {
                if self.cgroup_id.is_none() {
                    return Err(invalid("active agent requires a cgroup"));
                }
                if self.pid.is_none() {
                    return Err(invalid("active agent requires a pid"));
                }
            }
            AgentState::Terminated | AgentState::Failed => {
                if self.pid.is_some() {
                    return Err(invalid("terminal agent must not retain a pid"));
                }
            }
        }
        Ok(())
    }

    pub fn attach_cgroup(&mut self, cgroup_id: u64) -> Result<()> {
        if cgroup_id == 0 {
            return Err(invalid("cgroup_id 0 is reserved"));
        }
        self.cgroup_id = Some(cgroup_id);
        self.validate()
    }

    pub fn attach_pid(&mut self, pid: u32) -> Result<()> {
        if pid == 0 {
            return Err(invalid("pid 0 is reserved"));
        }
        self.pid = Some(pid);
        self.validate()
    }

    pub fn transition(&mut self, next: AgentState) -> Result<()> {
        self.state.validate_transition(next)?;
        if next.is_terminal() {
            self.pid = None;
        }
        self.state = next;
        self.validate()
    }

    pub fn advance_generation(&mut self) -> Generation {
        self.generation = self.generation.next();
        self.generation
    }

    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id.as_str(),
            "generation": self.generation.get(),
            "cgroup_id": self.cgroup_id,
            "pid": self.pid,
            "parent": self.parent.as_ref().map(AgentId::as_str),
            "kind": self.kind.as_str(),
            "trust": self.trust.as_str(),
            "manifest_digest": self.manifest_digest.as_str(),
            "image_digest": self.image_digest.as_str(),
            "caps": self.caps.to_json(),
            "resources": self.resources.to_json(),
            "context": self.context.as_str(),
            "model": self.model.to_json(),
            "state": self.state.as_str(),
            "restart": self.restart.to_json(),
            "trace": self.trace.as_str()
        })
    }

    pub fn from_json(value: &Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| invalid("agent control block must be an object"))?;
        ensure_known(
            object,
            &[
                "id",
                "generation",
                "cgroup_id",
                "pid",
                "parent",
                "kind",
                "trust",
                "manifest_digest",
                "image_digest",
                "caps",
                "resources",
                "context",
                "model",
                "state",
                "restart",
                "trace",
            ],
        )?;
        let block = Self {
            id: AgentId::parse(get_str(object, "id")?)?,
            generation: Generation::new(get_u64(object, "generation")?),
            cgroup_id: opt_u64(object, "cgroup_id")?,
            pid: opt_pid(object)?,
            parent: opt_agent_id(object, "parent")?,
            kind: AgentKind::parse(get_str(object, "kind")?)?,
            trust: TrustTier::parse(get_str(object, "trust")?)?,
            manifest_digest: Digest::parse(get_str(object, "manifest_digest")?)?,
            image_digest: Digest::parse(get_str(object, "image_digest")?)?,
            caps: CapabilitySet::from_json(
                object
                    .get("caps")
                    .ok_or_else(|| invalid("agent control block missing caps"))?,
            )?,
            resources: ResourceLimits::from_json(
                object
                    .get("resources")
                    .ok_or_else(|| invalid("agent control block missing resources"))?,
            )?,
            context: ContextId::parse(get_str(object, "context")?)?,
            model: ModelPolicy::from_json(
                object
                    .get("model")
                    .ok_or_else(|| invalid("agent control block missing model"))?,
            )?,
            state: AgentState::parse(get_str(object, "state")?)?,
            restart: RestartPolicy::from_json(
                object
                    .get("restart")
                    .ok_or_else(|| invalid("agent control block missing restart"))?,
            )?,
            trace: TraceId::parse(get_str(object, "trace")?)?,
        };
        block.validate()?;
        Ok(block)
    }
}

fn opt_u64(object: &Map<String, Value>, key: &str) -> Result<Option<u64>> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number
            .as_u64()
            .map(Some)
            .ok_or_else(|| invalid(format!("field '{key}' must be a non-negative integer"))),
        Some(_) => Err(invalid(format!("field '{key}' must be an integer or null"))),
    }
}

fn opt_pid(object: &Map<String, Value>) -> Result<Option<u32>> {
    let Some(value) = opt_u64(object, "pid")? else {
        return Ok(None);
    };
    u32::try_from(value)
        .map(Some)
        .map_err(|_| invalid("pid does not fit u32"))
}

fn opt_agent_id(object: &Map<String, Value>, key: &str) -> Result<Option<AgentId>> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => AgentId::parse(value.clone()).map(Some),
        Some(_) => Err(invalid(format!("field '{key}' must be a string or null"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cap::{Capability, PathRights};
    use crate::state::{AgentKind, ModelMode, TrustTier};

    fn digest() -> Digest {
        Digest::zero()
    }

    fn context() -> ContextId {
        ContextId::parse("ctx-test").unwrap()
    }

    fn trace() -> TraceId {
        TraceId::parse("t-test").unwrap()
    }

    fn model() -> ModelPolicy {
        ModelPolicy {
            mode: ModelMode::Local,
            profile: Some("local-small".to_string()),
            max_tokens: 8192,
        }
    }

    fn block() -> AgentControlBlock {
        AgentControlBlock::new(
            AgentId::parse("a-assistant").unwrap(),
            AgentKind::App,
            TrustTier::T2,
            digest(),
            digest(),
            CapabilitySet::new(vec![Capability::Path {
                path: "/work".to_string(),
                rights: PathRights::READ_WRITE,
            }]),
            context(),
            model(),
            trace(),
        )
        .unwrap()
    }

    #[test]
    fn acb_json_roundtrip() {
        let mut block = block();
        block.attach_cgroup(42).unwrap();
        block.transition(AgentState::Admitted).unwrap();
        block.transition(AgentState::Ready).unwrap();
        block.attach_pid(1234).unwrap();
        block.transition(AgentState::Running).unwrap();
        let json = block.to_json();
        let parsed = AgentControlBlock::from_json(&json).unwrap();
        assert_eq!(parsed, block);
    }

    #[test]
    fn active_state_requires_cgroup_and_pid() {
        let mut block = block();
        block.attach_cgroup(42).unwrap();
        block.state = AgentState::Running;
        assert!(block.validate().is_err());
        block.attach_pid(99).unwrap();
        assert!(block.validate().is_ok());
    }

    #[test]
    fn transition_to_terminal_clears_pid() {
        let mut block = block();
        block.attach_cgroup(42).unwrap();
        block.transition(AgentState::Admitted).unwrap();
        block.transition(AgentState::Ready).unwrap();
        block.attach_pid(99).unwrap();
        block.transition(AgentState::Running).unwrap();
        block.transition(AgentState::Terminated).unwrap();
        assert_eq!(block.pid, None);
        assert_eq!(block.state, AgentState::Terminated);
    }

    #[test]
    fn illegal_transition_is_rejected() {
        let mut block = block();
        assert!(block.transition(AgentState::Running).is_err());
        assert_eq!(block.state, AgentState::Created);
    }

    #[test]
    fn generation_advances() {
        let mut block = block();
        assert_eq!(block.generation.get(), 1);
        assert_eq!(block.advance_generation().get(), 2);
    }

    #[test]
    fn self_parent_is_rejected() {
        let mut block = block();
        block.parent = Some(block.id.clone());
        assert!(block.validate().is_err());
    }

    #[test]
    fn unknown_fields_are_rejected_by_acb_parser() {
        let mut json = block().to_json();
        json["future_field"] = json!(true);
        assert!(AgentControlBlock::from_json(&json).is_err());
    }
}
