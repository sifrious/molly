//! The Milestone 1 workflow loader: a strict subset of the format in the December 6
//! handoff. Unknown keys are refused, and so is any workflow that would bypass the
//! mandatory policy: independent verification, local-only inference, and finalizing
//! only after verification passed.
//!
//! A workflow may set `runtime.durable`, `supervision` and the `when` of a stage, and
//! nothing reads them yet. MOLLY-FLOW (MME-9524) will.

use std::collections::HashMap;

use serde::Deserialize;

use crate::DEFAULT_REQUEST_TIMEOUT_S;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workflow {
    pub version: u32,
    pub name: String,
    pub runtime: Runtime,
    pub workspace: WorkspacePolicy,
    pub retrieval: Retrieval,
    pub stages: Vec<Stage>,
    pub supervision: Supervision,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Runtime {
    pub execution: String,
    pub inference: String,
    pub durable: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspacePolicy {
    pub isolation: String,
    pub protect_tests: bool,
    pub freeze_base_revision: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Retrieval {
    pub strategy: String,
    pub max_context_tokens: usize,
    pub require_provenance: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    pub id: String,
    pub uses: String,
    pub model: Option<String>,
    /// Seconds allowed for one model request (default 600). Reasoning models can need more.
    pub request_timeout_s: Option<u64>,
    /// How long Ollama keeps the model loaded after a request: seconds, or -1 for forever.
    /// Omitted: Ollama's own default (5 minutes).
    pub keep_alive: Option<i64>,
    /// Send one empty request before the first attempt, so loading and first-prompt
    /// costs are not charged to a timed attempt.
    pub warmup: Option<bool>,
    pub max_attempts: Option<usize>,
    pub when: Option<String>,
    pub retry_to: Option<String>,
    pub requires: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Supervision {
    pub mode: String,
    pub report: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkflowError {
    Parse(String),
    Policy(String),
}

impl std::fmt::Display for WorkflowError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WorkflowError::Parse(message) => {
                write!(formatter, "workflow does not parse: {message}")
            }
            WorkflowError::Policy(message) => {
                write!(formatter, "workflow breaks mandatory policy: {message}")
            }
        }
    }
}

/// The longest `request_timeout_s` a workflow may ask for: 24 hours.
pub const MAX_REQUEST_TIMEOUT_S: u64 = 86_400;

const KNOWN_STAGES: &[&str] = &[
    "graph.retrieve",
    "verification.red",
    "agent.patch",
    "verification.independent",
    "agent.repair",
    "evidence.finalize",
];

impl Workflow {
    #[must_use]
    pub fn stage(&self, uses: &str) -> Option<&Stage> {
        self.stages.iter().find(|stage| stage.uses == uses)
    }

    /// A stage whose id matches `id` after trimming and ASCII case folding.
    #[must_use]
    pub fn stage_by_id(&self, id: &str) -> Option<&Stage> {
        let key = normalize_stage_id(id);
        self.stages
            .iter()
            .find(|stage| normalize_stage_id(&stage.id) == key)
    }

    /// The local model that the workflow names for patches and repairs.
    #[must_use]
    pub fn model(&self) -> &str {
        self.stage("agent.patch")
            .and_then(|stage| stage.model.as_deref())
            .unwrap_or_default()
    }

    /// True when the patch stage asks to warm up the model before the first attempt.
    #[must_use]
    pub fn warms_up(&self) -> bool {
        self.stage("agent.patch")
            .and_then(|stage| stage.warmup)
            .unwrap_or(false)
    }

    /// Seconds allowed for one model request, from the patch stage or the default.
    #[must_use]
    pub fn request_timeout_s(&self) -> u64 {
        self.stage("agent.patch")
            .and_then(|stage| stage.request_timeout_s)
            .unwrap_or(DEFAULT_REQUEST_TIMEOUT_S)
    }

    /// How long Ollama keeps the patch model loaded, or None for Ollama's own default.
    #[must_use]
    pub fn keep_alive(&self) -> Option<i64> {
        self.stage("agent.patch").and_then(|stage| stage.keep_alive)
    }

    /// True when the workflow runs one atomic task: a meaningful RED on the unpatched base and a
    /// locked test contract come before the first model request (MME-9517). A workflow without a
    /// `verification.red` stage runs as before.
    #[must_use]
    pub fn requires_red(&self) -> bool {
        self.stage("verification.red").is_some()
    }

    /// The patch attempts plus the repair attempts.
    #[must_use]
    pub fn max_attempts(&self) -> usize {
        let patches = self
            .stage("agent.patch")
            .and_then(|stage| stage.max_attempts)
            .unwrap_or(1);
        let repairs = self
            .stage("agent.repair")
            .and_then(|stage| stage.max_attempts)
            .unwrap_or(0);
        patches + repairs
    }
}

/// Why the `verification.red` stage of a workflow is wrong, if it is: it can be skipped, it has
/// settings that only a model stage reads, or it comes after the code changed.
fn red_problem(workflow: &Workflow) -> Option<String> {
    let red = workflow
        .stages
        .iter()
        .position(|stage| stage.uses == "verification.red")?;
    let stage = workflow.stages.get(red)?;
    if stage.when.is_some() || stage.requires.is_some() || stage.retry_to.is_some() {
        return Some(
            "verification.red cannot be skipped: remove when, requires and retry_to from it"
                .to_owned(),
        );
    }
    if stage.model.is_some() || stage.max_attempts.is_some() {
        return Some(
            "verification.red runs the task's own commands once: it takes no model and no max_attempts"
                .to_owned(),
        );
    }
    let patch = workflow
        .stages
        .iter()
        .position(|stage| stage.uses == "agent.patch");
    if patch.is_some_and(|patch| patch < red) {
        return Some("verification.red must come before agent.patch".to_owned());
    }
    None
}

fn normalize_stage_id(id: &str) -> String {
    id.trim().to_ascii_lowercase()
}

/// After trimming, a stage id or `retry_to` must be non-empty ASCII `[A-Za-z0-9_-]`.
///
/// Unicode case folding (`Straße` vs `STRASSE`) is not used: no case-folding crate is
/// in the lockfile, and these identifiers are ASCII names like `inspect`.
fn is_allowed_stage_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// Parse and check a workflow.
///
/// # Errors
///
/// [`WorkflowError::Parse`] for bad YAML or unknown keys, [`WorkflowError::Policy`] for a
/// workflow that would bypass mandatory policy.
pub fn load_workflow(bytes: &[u8]) -> Result<Workflow, WorkflowError> {
    let workflow: Workflow =
        serde_yaml::from_slice(bytes).map_err(|error| WorkflowError::Parse(error.to_string()))?;
    check_workflow(workflow)
}

/// The Milestone 1 rules, shared by [`load_workflow`] and the MOLLY-FLOW projection in
/// [`crate::flow::project`], so a projected workflow meets the same checks as a file.
pub(crate) fn check_workflow(mut workflow: Workflow) -> Result<Workflow, WorkflowError> {
    let policy = |message: &str| Err(WorkflowError::Policy(message.to_owned()));

    if workflow.version != 1 {
        return policy("only version 1 is supported");
    }
    if workflow.runtime.execution != "native-rust" || workflow.runtime.inference != "local-only" {
        return policy("runtime must be native-rust with local-only inference");
    }
    if workflow.workspace.isolation != "required"
        || !workflow.workspace.protect_tests
        || !workflow.workspace.freeze_base_revision
    {
        return policy("workspace isolation, protected tests and a frozen base are mandatory");
    }
    if !matches!(
        workflow.retrieval.strategy.as_str(),
        "lexical" | "three_graph"
    ) || !workflow.retrieval.require_provenance
    {
        return policy("retrieval must use lexical or three_graph strategy with provenance");
    }
    if workflow.retrieval.max_context_tokens == 0 {
        return policy("retrieval.max_context_tokens must be at least 1");
    }
    if let Some(stage) = workflow
        .stages
        .iter()
        .find(|stage| !KNOWN_STAGES.contains(&stage.uses.as_str()))
    {
        return Err(WorkflowError::Policy(format!(
            "unknown stage type {}",
            stage.uses
        )));
    }
    if workflow.stage("verification.independent").is_none() {
        return policy("a workflow must include verification.independent");
    }
    match workflow.stage("evidence.finalize") {
        Some(stage) if stage.requires.as_deref() == Some("verification.passed") => {}
        _ => return policy("evidence.finalize must require verification.passed"),
    }
    if let Some(stage) = workflow.stage("agent.patch") {
        if stage.model.as_deref().is_none_or(str::is_empty) {
            return policy("agent.patch needs a local model");
        }
    }
    if let Some(problem) = red_problem(&workflow) {
        return Err(WorkflowError::Policy(problem));
    }

    for stage in &workflow.stages {
        if let Some(max_attempts) = stage.max_attempts {
            if max_attempts == 0 {
                return Err(WorkflowError::Policy(
                    "max_attempts must be at least 1".to_string(),
                ));
            }
        }
    }

    for stage in &workflow.stages {
        if stage.uses != "agent.patch"
            && (stage.request_timeout_s.is_some()
                || stage.keep_alive.is_some()
                || stage.warmup.is_some())
        {
            return Err(WorkflowError::Policy(format!(
                "request_timeout_s, keep_alive and warmup are read from the agent.patch stage only (stage {:?} would ignore them)",
                stage.id
            )));
        }
        if stage.request_timeout_s == Some(0) {
            return policy("request_timeout_s must be at least 1");
        }
        if stage
            .request_timeout_s
            .is_some_and(|seconds| seconds > MAX_REQUEST_TIMEOUT_S)
        {
            return Err(WorkflowError::Policy(format!(
                "request_timeout_s must be at most {MAX_REQUEST_TIMEOUT_S} (24 hours)"
            )));
        }
        if stage.keep_alive.is_some_and(|keep_alive| keep_alive < -1) {
            return policy("keep_alive must be -1 (forever) or a number of seconds");
        }
    }

    // Duplicates are reported with the ids as written, before trimming, so a
    // trailing space stays visible inside the quotes. Tab and newline are
    // escaped with Rust's Debug quoting so the error stays on one line.
    let mut seen_ids = HashMap::new();
    for stage in &workflow.stages {
        let key = normalize_stage_id(&stage.id);
        if let Some(first) = seen_ids.get(&key) {
            return Err(WorkflowError::Policy(format!(
                "duplicate stage id {first:?} and {:?}",
                stage.id
            )));
        }
        seen_ids.insert(key, stage.id.clone());
    }

    let mut seen_uses = std::collections::HashSet::new();
    for stage in &workflow.stages {
        if !seen_uses.insert(&stage.uses) {
            return Err(WorkflowError::Policy(format!(
                "duplicate stage type {}",
                stage.uses
            )));
        }
    }

    for stage in &mut workflow.stages {
        if stage.id.trim().is_empty() {
            return Err(WorkflowError::Policy(format!(
                "stage id {:?} is empty after trimming",
                stage.id
            )));
        }
        stage.id = stage.id.trim().to_owned();
        if let Some(retry_to) = stage.retry_to.as_mut() {
            if retry_to.trim().is_empty() {
                return Err(WorkflowError::Policy(format!(
                    "retry_to {:?} is empty after trimming",
                    retry_to
                )));
            }
            *retry_to = retry_to.trim().to_owned();
        }
    }

    for stage in &workflow.stages {
        if !is_allowed_stage_id(&stage.id) {
            return Err(WorkflowError::Policy(format!(
                "stage id {:?} must match [A-Za-z0-9_-]",
                stage.id
            )));
        }
        if let Some(retry_to) = &stage.retry_to {
            if !is_allowed_stage_id(retry_to) {
                return Err(WorkflowError::Policy(format!(
                    "retry_to {retry_to:?} must match [A-Za-z0-9_-]"
                )));
            }
            if workflow.stage_by_id(retry_to).is_none() {
                return Err(WorkflowError::Policy(format!(
                    "retry_to {retry_to:?} does not name a stage"
                )));
            }
        }
    }

    Ok(workflow)
}
