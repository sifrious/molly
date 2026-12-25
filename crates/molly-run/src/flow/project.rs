//! Runs a MOLLY-FLOW workflow file with the Milestone 1 runner.
//!
//! `molly-core run` reads a workflow with [`load_run_workflow`]. A Milestone 1 or `workflow.v1`
//! file loads as it always did. A MOLLY-FLOW file is checked by [`load_flow`] and then projected onto the
//! Milestone 1 [`Workflow`] that the runner executes. The projected workflow goes through
//! [`check_workflow`], so every Milestone 1 rule applies to it too.
//!
//! What the projection changes:
//!
//! - Dropped: `policy_version`, `budgets`, `tools`, `depends_on`, `parallel_group`,
//!   `timeout_s`, `max_tokens`, `escalation` and `supervision.approval_before`. The approval
//!   stages are kept in [`RunWorkflow::approvals`] instead.
//! - `agent.plan` has no Milestone 1 stage and is dropped. No gate reads its output.
//! - `agent.research` and `agent.review` have no Milestone 1 stage. They are dropped only when
//!   the flow changes no code. A code-changing flow that has one is refused, because a reviewer
//!   can be a gate. A flow without `agent.patch` loads, and `read_inputs` refuses to run it.
//! - `tests.materialize` runs as `verification.red`. The Milestone 1 RED gate runs the task's own
//!   commands on the frozen base. It does not write tests from the criteria.
//! - `hybrid`, `structural` and `three_graph` retrieval become `lexical`. `molly-core run` takes
//!   no knowledge store, so `three_graph` would otherwise stop every flow that asks for it.
//!   Retrieval only supplies context, and every strategy keeps provenance.
//! - A flow that changes code and has no RED stage gets the gate that [`load_flow`] adds.
//! - `when` survives only as `verification.failed` on `agent.repair`, and `retry_to` only as a
//!   repair that returns to `verification.independent`. The Milestone 1 loop does exactly that
//!   after a failed verification. Any other condition is refused, not ignored.
//! - A flow that asks for a person's approval gets that approval in [`RunWorkflow::approvals`].
//!   `read_inputs` runs such a workflow only with a human approval boundary.

use crate::flow::{Condition, Flow, FlowError, PlannedStage, StageKind, load_flow};
use crate::workflow::{
    Retrieval, Runtime, Stage, Supervision, Workflow, WorkflowError, WorkspacePolicy,
    check_workflow, load_workflow_v1,
};

/// Keys that only a MOLLY-FLOW stage may have. The Milestone 1 loader refuses them as unknown.
const FLOW_STAGE_KEYS: [&str; 7] = [
    "depends_on",
    "parallel_group",
    "timeout_s",
    "tools",
    "max_tokens",
    "approval_required",
    "escalation",
];

/// A workflow ready for the Milestone 1 runner.
#[derive(Debug, Clone)]
pub struct RunWorkflow {
    pub workflow: Workflow,
    /// The stages that wait for a person's approval, by id. Always empty for a Milestone 1 file.
    pub approvals: Vec<String>,
}

/// Read a workflow file the way `molly-core run` does.
///
/// A Milestone 1 or `workflow.v1` file goes through [`load_workflow_v1`], which accepts every
/// Milestone 1 file and adds the `workflow.v1` keys (profiles, providers, budget, routed models).
/// `read_inputs` then refuses what the loop cannot run. A file in the MOLLY-FLOW format is
/// checked by [`load_flow`], so the flow unknown-key and policy rules apply, and then projected
/// as described in this module.
///
/// # Errors
///
/// [`WorkflowError::Parse`] for bad YAML or an unknown key, and [`WorkflowError::Policy`] for a
/// workflow that breaks a mandatory rule or has a stage the Milestone 1 runner cannot run as
/// written.
pub fn load_run_workflow(bytes: &[u8]) -> Result<RunWorkflow, WorkflowError> {
    let milestone_one = match load_workflow_v1(bytes) {
        Ok(workflow) => {
            return Ok(RunWorkflow {
                workflow,
                approvals: Vec::new(),
            });
        }
        Err(error) => error,
    };
    if !is_flow_format(bytes) {
        return Err(milestone_one);
    }
    let flow = load_flow(bytes).map_err(flow_error)?;
    project(&flow)
}

/// True when a workflow file is written in the MOLLY-FLOW format: it sets `policy_version` or
/// `budgets` at the top, or a stage sets a key only MOLLY-FLOW has. A file that is neither is
/// judged by the Milestone 1 loader alone.
fn is_flow_format(bytes: &[u8]) -> bool {
    let Ok(serde_yaml::Value::Mapping(top)) = serde_yaml::from_slice::<serde_yaml::Value>(bytes)
    else {
        return false;
    };
    if top.contains_key("policy_version") || top.contains_key("budgets") {
        return true;
    }
    top.get("stages")
        .and_then(serde_yaml::Value::as_sequence)
        .is_some_and(|stages| {
            stages.iter().any(|stage| {
                stage
                    .as_mapping()
                    .is_some_and(|keys| FLOW_STAGE_KEYS.iter().any(|key| keys.contains_key(*key)))
            })
        })
}

fn flow_error(error: FlowError) -> WorkflowError {
    match error {
        FlowError::Parse(message) => WorkflowError::Parse(message),
        FlowError::Policy(message) => WorkflowError::Policy(message),
        other => WorkflowError::Parse(other.to_string()),
    }
}

/// Project a checked flow onto the Milestone 1 workflow and check the result.
fn project(flow: &Flow) -> Result<RunWorkflow, WorkflowError> {
    let definition = &flow.definition;
    let patch_model = flow
        .stages
        .iter()
        .find(|stage| stage.kind == StageKind::AgentPatch)
        .and_then(|stage| stage.source.model.as_deref());

    let mut stages = Vec::new();
    let mut approvals = Vec::new();
    for planned in &flow.stages {
        if planned.needs_approval {
            approvals.push(planned.id.clone());
        }
        if let Some(stage) = milestone_stage(flow, planned, patch_model)? {
            stages.push(stage);
        }
    }

    // A projected flow uses nothing `workflow.v1` adds: no profile, provider list, budget or
    // file size limit. `check_workflow` refuses a projection that would.
    let workflow = Workflow {
        schema_version: None,
        budget: None,
        version: definition.version,
        name: definition.name.clone(),
        runtime: Runtime {
            execution: definition.runtime.execution.clone(),
            inference: definition.runtime.inference.clone(),
            providers: None,
            durable: definition.runtime.durable,
            max_file_bytes: None,
        },
        workspace: WorkspacePolicy {
            isolation: definition.workspace.isolation.clone(),
            protect_tests: definition.workspace.protect_tests,
            freeze_base_revision: definition.workspace.freeze_base_revision,
        },
        retrieval: Retrieval {
            strategy: milestone_strategy(&definition.retrieval.strategy).to_owned(),
            max_context_tokens: definition.retrieval.max_context_tokens,
            require_provenance: definition.retrieval.require_provenance,
        },
        stages,
        supervision: Supervision {
            mode: definition.supervision.mode.clone(),
            report: definition.supervision.report.clone(),
        },
    };
    Ok(RunWorkflow {
        workflow: check_workflow(workflow)?,
        approvals,
    })
}

/// The Milestone 1 retrieval strategy for a flow strategy. The runner has two: `lexical`, which
/// needs no graph store, and `three_graph`, which needs a knowledge store that `molly-core run`
/// does not take.
fn milestone_strategy(strategy: &str) -> &str {
    match strategy {
        "hybrid" | "structural" | "three_graph" => "lexical",
        other => other,
    }
}

/// The Milestone 1 stage for a flow stage, or `None` when the stage is dropped.
fn milestone_stage(
    flow: &Flow,
    planned: &PlannedStage,
    patch_model: Option<&str>,
) -> Result<Option<Stage>, WorkflowError> {
    let kind = planned.kind;
    let uses = match kind {
        StageKind::GraphRetrieve => "graph.retrieve",
        StageKind::TestsMaterialize | StageKind::VerificationRed => "verification.red",
        StageKind::AgentPatch => "agent.patch",
        StageKind::AgentRepair => "agent.repair",
        StageKind::VerificationIndependent => "verification.independent",
        StageKind::EvidenceFinalize => "evidence.finalize",
        StageKind::AgentPlan => return Ok(None),
        StageKind::AgentResearch | StageKind::AgentReview => {
            if flow.mutating {
                return Err(WorkflowError::Policy(format!(
                    "stage {:?} ({kind}) has no Milestone 1 stage, and this workflow changes code",
                    planned.id
                )));
            }
            return Ok(None);
        }
    };

    let source = &planned.source;
    let model_allowed = match kind {
        StageKind::AgentPatch => true,
        StageKind::AgentRepair => source.model.is_none() || source.model.as_deref() == patch_model,
        _ => source.model.is_none(),
    };
    if !model_allowed {
        return Err(unsupported(planned, "model"));
    }
    if source.max_attempts.is_some()
        && !matches!(kind, StageKind::AgentPatch | StageKind::AgentRepair)
    {
        return Err(unsupported(planned, "max_attempts"));
    }

    let when = match &planned.when {
        Condition::Always => None,
        Condition::VerificationFailed if kind == StageKind::AgentRepair => {
            Some("verification.failed".to_owned())
        }
        _ => return Err(unsupported(planned, "when")),
    };
    let requires = match planned.requires.as_slice() {
        [] | [Condition::Always] => None,
        [Condition::VerificationPassed] => Some("verification.passed".to_owned()),
        _ => return Err(unsupported(planned, "requires")),
    };
    let retry_to = match planned.retry_to {
        None => None,
        Some(target)
            if kind == StageKind::AgentRepair
                && flow.stages[target].kind == StageKind::VerificationIndependent =>
        {
            Some(flow.stages[target].id.clone())
        }
        Some(_) => return Err(unsupported(planned, "retry_to")),
    };

    Ok(Some(Stage {
        id: planned.id.clone(),
        uses: uses.to_owned(),
        model: source.model.clone(),
        request_timeout_s: source.request_timeout_s,
        keep_alive: source.keep_alive,
        warmup: source.warmup,
        max_attempts: source.max_attempts,
        when,
        retry_to,
        requires,
        profile: None,
    }))
}

fn unsupported(stage: &PlannedStage, key: &str) -> WorkflowError {
    WorkflowError::Policy(format!(
        "stage {:?}: {key} is not supported on this stage by the Milestone 1 runner",
        stage.id
    ))
}
