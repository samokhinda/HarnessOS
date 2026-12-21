//! HarnessOS agent kernel contracts.
//!
//! This crate is the first P0 slice of the Agent Kernel:
//! - validated identities and digests;
//! - `AgentControlBlock` (ACB) and lifecycle state machine;
//! - capability sets with attenuation as a testable security invariant;
//! - resource/restart/model policy types.
//!
//! It contains **no runtime, no registry, and no I/O**. `harnessd` will own
//! the live registry in P1; this crate is the shared contract.

pub mod acb;
pub mod cap;
pub mod error;
pub mod ids;
pub mod manifest;
pub mod state;

pub use acb::AgentControlBlock;
pub use cap::{Capability, CapabilitySet, NetProto, PathRights};
pub use error::{AgentCoreError, Result};
pub use harnessos_packages::PackageKind;
pub use ids::{AgentId, ContextId, Digest, Generation, TraceId};
pub use manifest::{
    app_manager_manifest, app_manager_manifest_unsigned, assistant_manifest,
    assistant_manifest_unsigned, validate_manifest_icon, worker_coder_manifest,
    worker_coder_manifest_unsigned, AgentManifest, Exposure, Lifecycle, ManifestMetadata,
    ManifestSpec, Orchestration, Origin, PackageDependency, RuntimeRequirement, ScheduleSpec,
    SecuritySpec, ServiceHealth, ServiceSpec, Trigger, WindowSpec, MANIFEST_API_VERSION,
};
pub use state::{
    AgentKind, AgentState, ModelMode, ModelPolicy, ResourceLimits, RestartPolicy, TrustTier,
};
