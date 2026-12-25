//! What a process works from. None of it changes while the process works on its run.

use serde_json::Value;

use crate::custom_steps::CustomStep;
use crate::dispatch::Consent;
use crate::knowledge::FrozenEvidencePack;
use crate::preflight::Preflight;
use crate::{PackItem, Task, Workflow};

/// The task and the workflow, as the caller gave them and as Molly reads them.
#[derive(Debug, Clone)]
pub struct Inputs {
    pub task: Task,
    pub task_file: Vec<u8>,
    pub workflow: Workflow,
    pub workflow_file: Vec<u8>,
    /// The consent that approves the frozen contract of a workflow, checked against the task.
    pub consent: Option<Consent>,
}

/// Everything that decides what a run does, besides its journal.
#[derive(Debug, Clone)]
pub struct Plan {
    pub run_id: String,
    /// Which process this is: 1 for the first, one more after each restart.
    pub epoch: u64,
    pub inputs: Inputs,
    /// The frozen revision of the repository.
    pub base: String,
    /// The files that the model gets to see.
    pub pack: Vec<PackItem>,
    /// The files that the model does not get, each with the reason.
    pub dropped: Vec<Value>,
    /// Why nobody can run the tests that the task asks for, as blockers.
    pub missing_tests: Vec<String>,
    /// Whether `vendor/` came from the folder of the repository, and not from the commit that the
    /// task names. Each process works it out again.
    pub vendor_from_folder: bool,
    /// Frozen three-graph evidence pack when native three-graph retrieval is enabled.
    pub evidence_pack: Option<FrozenEvidencePack>,
    /// Scoped custom loop steps loaded from <state>/loop-steps.json.
    pub custom_steps: Vec<CustomStep>,
    /// What this process found out about the machine before the model is asked. A failed check
    /// ends the run with `NOT_RUN` (MME-9774).
    pub preflight: Preflight,
}
