//! MOLLY-FLOW (MME-9524): declarative, versioned workflows for the standalone Rust loop.
//!
//! A workflow is a YAML file. [`load_flow`] parses it with unknown keys refused and enforces
//! the mandatory policy before anything runs: local-only inference, an isolated workspace
//! with protected tests and a frozen base, provenance for retrieval, independent
//! verification that cannot be skipped, finalizing only after verification passed, a
//! confirmed RED before any code change, bounded attempts, and a tool allowlist.
//!
//! [`FlowStore`] pins a run to the exact workflow bytes, the policy digest and the frozen
//! acceptance criteria when the run is created. Editing the source workflow afterwards does
//! not change the run, and a changed pinned copy stops it.
//!
//! [`FlowEngine`] executes the stages through a caller's [`StageExecutor`]. It records every
//! attempt before and after the executor runs, replays recorded attempts on resume instead of
//! repeating them, pauses for approvals, and writes every decision to `trace.jsonl`.
//!
//! The records in [`contract`] are portable durable workflow contracts: plain JSON for a
//! pinned definition, a run, a stage attempt, a lease and a trace event. They need no
//! external service, and the engine is the only scheduler. The Milestone 1 format read by
//! [`crate::workflow`] loads here unchanged.
//!
//! [`predefined`] ships nine workflows: bug-repair, feature, refactor, test-generation,
//! architecture-review, security-review, documentation, independent-verification and
//! research.

pub mod contract;
pub mod engine;
pub mod loader;
pub mod predefined;
pub mod project;
pub mod schema;
pub mod store;

pub use contract::{
    ApprovalDecision, ExecutionTrace, LeaseContract, LeaseRejection, PinnedDefinition,
    ReconcileAction, RunStatus, StageOutcome, StageRecord, StageStatus, TraceEvent, TraceLine,
    WorkflowRunRecord,
};
pub use engine::{FlowEngine, RunReport, StageExecutor, StageReport, StageRequest};
pub use loader::{Flow, PlannedStage, load_flow, policy_sha256};
pub use predefined::{PredefinedWorkflow, load_predefined};
pub use schema::{Condition, FlowDefinition, FlowStage, SUPPORTED_POLICY_VERSION, StageKind};
pub use store::{FlowStore, LoadedRun};

/// Why a workflow was refused or a run could not go on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlowError {
    /// The YAML does not parse, or has an unknown key.
    Parse(String),
    /// The workflow would weaken the mandatory policy, or its stage graph is not valid.
    Policy(String),
    /// A run or a predefined workflow does not exist.
    NotFound(String),
    /// A file of the run cannot be read or written.
    Store(String),
    /// What the run is pinned to changed after it was created.
    Pin(String),
    Lease(LeaseRejection),
    /// The recorded attempts do not follow from the pinned workflow.
    History(String),
    /// A decision does not fit the run's state.
    Decision(String),
}

impl std::fmt::Display for FlowError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FlowError::Parse(message) => write!(formatter, "workflow does not parse: {message}"),
            FlowError::Policy(message) => {
                write!(formatter, "workflow breaks mandatory policy: {message}")
            }
            FlowError::NotFound(message)
            | FlowError::Store(message)
            | FlowError::Decision(message) => formatter.write_str(message),
            FlowError::Pin(message) => write!(formatter, "pinned run refused: {message}"),
            FlowError::Lease(rejection) => write!(formatter, "lease refused: {rejection}"),
            FlowError::History(message) => {
                write!(
                    formatter,
                    "recorded history does not match the pinned workflow: {message}"
                )
            }
        }
    }
}

impl std::error::Error for FlowError {}
