//! The Milestone 1 workflow loader: a strict subset of the format in the December 6
//! handoff. Unknown keys are refused, and so is any workflow that would bypass the
//! mandatory policy: independent verification, local-only inference, and finalizing
//! only after verification passed. MME-9524 generalizes this.

use serde::Deserialize;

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

const KNOWN_STAGES: &[&str] = &[
    "graph.retrieve",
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
    if workflow.retrieval.strategy != "lexical" || !workflow.retrieval.require_provenance {
        return policy("Milestone 1 supports lexical retrieval with provenance only");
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

    for stage in &workflow.stages {
        if let Some(max_attempts) = stage.max_attempts {
            if max_attempts == 0 {
                return Err(WorkflowError::Policy(
                    "max_attempts must be at least 1".to_string(),
                ));
            }
        }
    }

    // Check for duplicate stage IDs
    let mut seen_ids = std::collections::HashSet::new();
    for stage in &workflow.stages {
        let normalized_id = stage.id.trim().to_lowercase();
        if !seen_ids.insert(normalized_id) {
            return Err(WorkflowError::Policy(format!(
                "duplicate stage id {}",
                stage.id
            )));
        }
    }

    // Check for duplicate stage types
    let mut seen_uses = std::collections::HashSet::new();
    for stage in &workflow.stages {
        if !seen_uses.insert(&stage.uses) {
            return Err(WorkflowError::Policy(format!(
                "duplicate stage type {}",
                stage.uses
            )));
        }
    }

    Ok(workflow)
}
