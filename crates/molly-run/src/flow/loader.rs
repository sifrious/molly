//! Parse a MOLLY-FLOW workflow and enforce the mandatory policy before anything runs.
//!
//! [`load_flow`] returns a [`Flow`]: the definition plus a checked stage graph. A workflow
//! that would weaken a safety boundary is refused here, at load time, so no run can start
//! from it. The engine checks the same boundaries again while it runs.

use std::collections::{BTreeSet, HashMap};

use molly_verify::sha256_hex;
use serde_json::json;

use super::FlowError;
use super::schema::{
    Condition, Escalation, FlowDefinition, FlowStage, SUPPORTED_POLICY_VERSION, StageKind,
    is_stage_id, normalize_stage_id,
};
use crate::workflow::MAX_REQUEST_TIMEOUT_S;

/// The most dispatches one stage may ask for with `max_attempts`.
pub const MAX_POLICY_ATTEMPTS: usize = 10;

/// The longest `timeout_s` a stage may ask for: 24 hours.
pub const MAX_STAGE_TIMEOUT_S: u64 = 86_400;

pub const RETRIEVAL_STRATEGIES: &[&str] = &["lexical", "three_graph", "hybrid", "structural"];

/// The tools a stage may name. Anything else is refused.
pub const ALLOWED_TOOLS: &[&str] = &[
    "repo.read",
    "repo.search",
    "graph.query",
    "docs.read",
    "tests.run",
    WRITE_TOOL,
];

/// Tools that widen privileges. They are named here so the error can say why.
pub const FORBIDDEN_TOOLS: &[&str] = &[
    "shell.unrestricted",
    "network.egress",
    "tests.modify",
    "tests.delete",
    "inference.paid",
    "workspace.escape",
    "verification.bypass",
];

/// The one tool that writes to the candidate workspace. Only code-changing stages hold it.
pub const WRITE_TOOL: &str = "workspace.write";

/// Hosted inference providers. A model named `<provider>:<model>` or `<provider>/<model>` is
/// refused.
pub const REMOTE_MODEL_PROVIDERS: &[&str] = &[
    "openai",
    "anthropic",
    "azure",
    "bedrock",
    "vertex",
    "vertex_ai",
    "gemini",
    "google",
    "groq",
    "together",
    "openrouter",
    "fireworks",
    "cohere",
    "xai",
    "perplexity",
];

/// The id of the RED check the loader adds to a code-changing workflow that has none.
/// It has a dot, so no stage id written in a workflow can collide with it.
pub const IMPLICIT_RED_GATE_ID: &str = "red.gate";

/// The digest of the mandatory policy this build enforces. A run pins it, and a resume under
/// a different policy fails closed.
#[must_use]
pub fn policy_sha256() -> String {
    let stage_kinds: Vec<&str> = StageKind::ALL.iter().map(|kind| kind.uses()).collect();
    let descriptor = json!({
        "policy_version": SUPPORTED_POLICY_VERSION,
        "workflow_version": 1,
        "runtime": {"execution": "native-rust", "inference": "local-only"},
        "workspace": {"isolation": "required", "protect_tests": true, "freeze_base_revision": true},
        "retrieval": {"strategies": RETRIEVAL_STRATEGIES, "require_provenance": true},
        "stage_kinds": stage_kinds,
        "allowed_tools": ALLOWED_TOOLS,
        "forbidden_tools": FORBIDDEN_TOOLS,
        "write_tool": WRITE_TOOL,
        "remote_model_providers": REMOTE_MODEL_PROVIDERS,
        "max_policy_attempts": MAX_POLICY_ATTEMPTS,
        "max_stage_timeout_s": MAX_STAGE_TIMEOUT_S,
        "max_request_timeout_s": MAX_REQUEST_TIMEOUT_S,
        "authority": {
            "verified_green": "verification.independent",
            "red_confirmed": ["tests.materialize", "verification.red"],
            "finalize_requires": "verification.passed",
        },
    });
    sha256_hex(descriptor.to_string().as_bytes())
}

/// A checked workflow: the definition and its stage graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flow {
    pub definition: FlowDefinition,
    /// The stages in listing order, with the implicit RED gate when the loader added one.
    pub stages: Vec<PlannedStage>,
    /// True when a stage changes code.
    pub mutating: bool,
    /// True when the loader added [`IMPLICIT_RED_GATE_ID`].
    pub implicit_red_gate: bool,
    ancestors: Vec<BTreeSet<usize>>,
}

/// One stage with its references resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedStage {
    pub id: String,
    pub kind: StageKind,
    /// The stage as written, with ids trimmed. The implicit RED gate has a made-up one.
    pub source: FlowStage,
    /// Indexes into [`Flow::stages`] that settle before this stage.
    pub deps: Vec<usize>,
    pub when: Condition,
    pub requires: Vec<Condition>,
    pub retry_to: Option<usize>,
    pub max_attempts: usize,
    pub needs_approval: bool,
    pub escalation: Escalation,
    /// True for the RED gate the loader added.
    pub implicit: bool,
}

impl Flow {
    /// The index of the stage whose id matches `id` after trimming and ASCII case folding.
    #[must_use]
    pub fn index_of(&self, id: &str) -> Option<usize> {
        let key = normalize_stage_id(id);
        self.stages
            .iter()
            .position(|stage| normalize_stage_id(&stage.id) == key)
    }

    #[must_use]
    pub fn stage(&self, id: &str) -> Option<&PlannedStage> {
        self.index_of(id).map(|index| &self.stages[index])
    }

    /// The single `evidence.finalize` stage.
    #[must_use]
    pub fn finalize_index(&self) -> usize {
        self.stages
            .iter()
            .position(|stage| stage.kind == StageKind::EvidenceFinalize)
            .unwrap_or_default()
    }

    /// Every stage that runs after `index`, directly or through other stages.
    #[must_use]
    pub fn descendants(&self, index: usize) -> Vec<usize> {
        (0..self.stages.len())
            .filter(|other| self.ancestors[*other].contains(&index))
            .collect()
    }

    /// True when `ancestor` settles before `index` through `depends_on`.
    #[must_use]
    pub fn runs_before(&self, ancestor: usize, index: usize) -> bool {
        self.ancestors[index].contains(&ancestor)
    }

    /// True when the stage at `index` has a `retry_to`. A retry source never gets extra
    /// attempts from a loop, so every loop is bounded by its source's `max_attempts`.
    #[must_use]
    pub fn is_retry_source(&self, index: usize) -> bool {
        self.stages[index].retry_to.is_some()
    }

    /// True when a stage runs on `stage.<id>.failed` for this stage, so its failure is a
    /// branch and not the end of the run.
    #[must_use]
    pub fn handles_failure_of(&self, index: usize) -> bool {
        let id = &self.stages[index].id;
        self.stages
            .iter()
            .any(|stage| matches!(&stage.when, Condition::StageFailed(other) if other == id))
    }

    /// The local model for a stage: its own, or the `agent.patch` model for other agent
    /// stages, as in Milestone 1.
    #[must_use]
    pub fn model_for(&self, index: usize) -> Option<&str> {
        let stage = &self.stages[index];
        stage.source.model.as_deref().or_else(|| {
            if stage.kind.is_model() {
                self.stages
                    .iter()
                    .find(|other| other.kind == StageKind::AgentPatch)
                    .and_then(|other| other.source.model.as_deref())
            } else {
                None
            }
        })
    }
}

fn policy<T>(message: impl Into<String>) -> Result<T, FlowError> {
    Err(FlowError::Policy(message.into()))
}

/// Parse and check a workflow.
///
/// # Errors
///
/// [`FlowError::Parse`] for bad YAML or an unknown key, [`FlowError::Policy`] for a workflow
/// that would weaken the mandatory policy or whose stage graph is not valid.
pub fn load_flow(bytes: &[u8]) -> Result<Flow, FlowError> {
    let definition: FlowDefinition =
        serde_yaml::from_slice(bytes).map_err(|error| FlowError::Parse(error.to_string()))?;
    check_header(&definition)?;
    let stages = trimmed_stages(&definition)?;
    plan(definition, stages)
}

fn check_header(definition: &FlowDefinition) -> Result<(), FlowError> {
    if definition.version != 1 {
        return policy("only version 1 is supported");
    }
    if definition.name.trim().is_empty() {
        return policy("a workflow needs a name");
    }
    if definition.policy_version != SUPPORTED_POLICY_VERSION {
        return policy(format!(
            "policy_version {:?} is not supported. This build enforces {SUPPORTED_POLICY_VERSION}",
            definition.policy_version
        ));
    }
    if definition.runtime.execution != "native-rust" || definition.runtime.inference != "local-only"
    {
        return policy("runtime must be native-rust with local-only inference");
    }
    let workspace = &definition.workspace;
    if workspace.isolation != "required"
        || !workspace.protect_tests
        || !workspace.freeze_base_revision
    {
        return policy("workspace isolation, protected tests and a frozen base are mandatory");
    }
    let retrieval = &definition.retrieval;
    if !RETRIEVAL_STRATEGIES.contains(&retrieval.strategy.as_str()) || !retrieval.require_provenance
    {
        return policy(
            "retrieval must use the lexical, three_graph, hybrid or structural strategy with provenance",
        );
    }
    if retrieval.max_context_tokens == 0 {
        return policy("retrieval.max_context_tokens must be at least 1");
    }
    let budgets = &definition.budgets;
    if budgets.max_tokens == Some(0) {
        return policy("budgets.max_tokens must be at least 1");
    }
    if budgets.max_duration_s == Some(0) {
        return policy("budgets.max_duration_s must be at least 1");
    }
    if budgets.max_total_attempts == Some(0) {
        return policy("budgets.max_total_attempts must be at least 1");
    }
    if definition.stages.is_empty() {
        return policy("a workflow needs stages");
    }
    Ok(())
}

/// Trim ids and references, and refuse empty, non-ASCII and duplicate ids.
fn trimmed_stages(definition: &FlowDefinition) -> Result<Vec<FlowStage>, FlowError> {
    // Duplicates are reported with the ids as written, before trimming, so a trailing space
    // stays visible inside the quotes.
    let mut seen = HashMap::new();
    for stage in &definition.stages {
        let key = normalize_stage_id(&stage.id);
        if let Some(first) = seen.get(&key) {
            return policy(format!("duplicate stage id {first:?} and {:?}", stage.id));
        }
        seen.insert(key, stage.id.clone());
    }

    let mut stages = definition.stages.clone();
    for stage in &mut stages {
        stage.id = trimmed("stage id", &stage.id)?;
        if let Some(retry_to) = stage.retry_to.as_mut() {
            *retry_to = trimmed("retry_to", retry_to)?;
        }
        if let Some(group) = stage.parallel_group.as_mut() {
            *group = trimmed("parallel_group", group)?;
        }
        for dependency in stage.depends_on.iter_mut().flatten() {
            *dependency = trimmed("depends_on", dependency)?;
        }
    }
    Ok(stages)
}

fn trimmed(what: &str, value: &str) -> Result<String, FlowError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return policy(format!("{what} {value:?} is empty after trimming"));
    }
    if !is_stage_id(trimmed) {
        return policy(format!("{what} {trimmed:?} must match [A-Za-z0-9_-]"));
    }
    Ok(trimmed.to_owned())
}

fn plan(definition: FlowDefinition, stages: Vec<FlowStage>) -> Result<Flow, FlowError> {
    let mut kinds = Vec::with_capacity(stages.len());
    for stage in &stages {
        let kind = StageKind::from_uses(&stage.uses)
            .map_or_else(|| policy(format!("unknown stage type {}", stage.uses)), Ok)?;
        check_stage(stage, kind)?;
        kinds.push(kind);
    }
    check_authority_stages(&stages, &kinds)?;

    let index: HashMap<String, usize> = stages
        .iter()
        .enumerate()
        .map(|(position, stage)| (normalize_stage_id(&stage.id), position))
        .collect();
    let resolve = |name: &str| index.get(&normalize_stage_id(name)).copied();

    let mut planned = Vec::with_capacity(stages.len());
    for (position, (stage, kind)) in stages.iter().zip(&kinds).enumerate() {
        let when = match &stage.when {
            Some(text) => condition(stage, "when", text, &resolve, &stages)?,
            None => Condition::Always,
        };
        let mut requires = Vec::new();
        for text in &stage.requires {
            requires.push(condition(stage, "requires", text, &resolve, &stages)?);
        }
        if when.stage() == Some(stage.id.as_str())
            || requires
                .iter()
                .any(|item| item.stage() == Some(stage.id.as_str()))
        {
            return policy(format!(
                "stage {:?} cannot read its own result in when or requires",
                stage.id
            ));
        }
        let retry_to = match &stage.retry_to {
            Some(target) => {
                let Some(target_index) = resolve(target) else {
                    return policy(format!("retry_to {target:?} does not name a stage"));
                };
                if target_index == position {
                    return policy(format!(
                        "retry_to cannot name the stage itself (stage {:?})",
                        stage.id
                    ));
                }
                Some(target_index)
            }
            None => None,
        };
        let needs_approval = stage.approval_required
            || definition
                .supervision
                .approval_before
                .iter()
                .any(|id| normalize_stage_id(id) == normalize_stage_id(&stage.id));
        planned.push(PlannedStage {
            id: stage.id.clone(),
            kind: *kind,
            source: stage.clone(),
            deps: Vec::new(),
            when,
            requires,
            retry_to,
            max_attempts: stage.max_attempts.unwrap_or(1),
            needs_approval,
            escalation: stage.escalation.unwrap_or_default(),
            implicit: false,
        });
    }
    for id in &definition.supervision.approval_before {
        if resolve(id).is_none() {
            return policy(format!(
                "supervision.approval_before names {id:?}, which is not a stage"
            ));
        }
    }

    resolve_dependencies(&mut planned, &resolve)?;
    let mutating = kinds.iter().any(|kind| kind.is_mutating());
    let has_red = kinds.iter().any(|kind| kind.confirms_red());
    let implicit_red_gate = mutating && !has_red;
    if implicit_red_gate {
        add_red_gate(&mut planned)?;
    }
    let ancestors = ancestors(&planned)?;

    let flow = Flow {
        definition,
        stages: planned,
        mutating,
        implicit_red_gate,
        ancestors,
    };
    check_graph(&flow)?;
    Ok(flow)
}

fn condition(
    stage: &FlowStage,
    key: &str,
    text: &str,
    resolve: &impl Fn(&str) -> Option<usize>,
    stages: &[FlowStage],
) -> Result<Condition, FlowError> {
    let parsed = Condition::parse(text)
        .map_err(|message| FlowError::Policy(format!("stage {:?}: {key}: {message}", stage.id)))?;
    // Store the id as the named stage writes it, so the engine compares one spelling.
    let canonical = |id: &str| match resolve(id) {
        Some(target) => Ok(stages[target].id.clone()),
        None => policy(format!(
            "stage {:?}: {key} names stage {id:?}, which is not a stage",
            stage.id
        )),
    };
    Ok(match parsed {
        Condition::StagePassed(id) => Condition::StagePassed(canonical(&id)?),
        Condition::StageFailed(id) => Condition::StageFailed(canonical(&id)?),
        other => other,
    })
}

fn check_stage(stage: &FlowStage, kind: StageKind) -> Result<(), FlowError> {
    let id = &stage.id;
    match stage.max_attempts {
        Some(0) => return policy(format!("max_attempts must be at least 1 (stage {id:?})")),
        Some(attempts) if attempts > MAX_POLICY_ATTEMPTS => {
            return policy(format!(
                "max_attempts must be at most {MAX_POLICY_ATTEMPTS} (stage {id:?} asks for {attempts})"
            ));
        }
        _ => {}
    }
    if !kind.is_model()
        && (stage.request_timeout_s.is_some()
            || stage.keep_alive.is_some()
            || stage.warmup.is_some())
    {
        return policy(format!(
            "request_timeout_s, keep_alive and warmup apply to agent stages only (stage {id:?} would ignore them)"
        ));
    }
    if stage.request_timeout_s == Some(0) {
        return policy("request_timeout_s must be at least 1");
    }
    if stage
        .request_timeout_s
        .is_some_and(|seconds| seconds > MAX_REQUEST_TIMEOUT_S)
    {
        return policy(format!(
            "request_timeout_s must be at most {MAX_REQUEST_TIMEOUT_S} (24 hours)"
        ));
    }
    if stage.keep_alive.is_some_and(|keep_alive| keep_alive < -1) {
        return policy("keep_alive must be -1 (forever) or a number of seconds");
    }
    if stage.timeout_s == Some(0) {
        return policy(format!("timeout_s must be at least 1 (stage {id:?})"));
    }
    if stage
        .timeout_s
        .is_some_and(|seconds| seconds > MAX_STAGE_TIMEOUT_S)
    {
        return policy(format!(
            "timeout_s must be at most {MAX_STAGE_TIMEOUT_S} (24 hours) (stage {id:?})"
        ));
    }
    if stage.max_tokens == Some(0) {
        return policy(format!("max_tokens must be at least 1 (stage {id:?})"));
    }
    if let Some(model) = &stage.model {
        if model.trim().is_empty() {
            return policy(format!("model is empty (stage {id:?})"));
        }
        if is_remote_model(model) {
            return policy(format!(
                "model {model:?} names a remote or paid provider, and inference is local-only (stage {id:?})"
            ));
        }
    }
    if kind == StageKind::AgentPatch && stage.model.is_none() {
        return policy("agent.patch needs a local model");
    }
    for tool in &stage.tools {
        let tool = tool.trim();
        if FORBIDDEN_TOOLS.contains(&tool) {
            return policy(format!(
                "tool {tool} widens privileges and is forbidden (stage {id:?})"
            ));
        }
        if !ALLOWED_TOOLS.contains(&tool) {
            return policy(format!(
                "unknown tool {tool:?} (stage {id:?}). Allowed tools: {}",
                ALLOWED_TOOLS.join(", ")
            ));
        }
        if tool == WRITE_TOOL && !kind.is_mutating() {
            return policy(format!(
                "only agent.patch and agent.repair may hold {WRITE_TOOL} (stage {id:?} uses {kind})"
            ));
        }
    }
    Ok(())
}

/// A model name that points at a hosted provider instead of a local model.
fn is_remote_model(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    lower.contains("://")
        || lower.starts_with("//")
        || REMOTE_MODEL_PROVIDERS.iter().any(|provider| {
            lower
                .strip_prefix(provider)
                .is_some_and(|rest| rest.starts_with(':') || rest.starts_with('/'))
        })
}

fn check_authority_stages(stages: &[FlowStage], kinds: &[StageKind]) -> Result<(), FlowError> {
    let count = |wanted: StageKind| kinds.iter().filter(|kind| **kind == wanted).count();
    match count(StageKind::VerificationIndependent) {
        0 => return policy("a workflow must include verification.independent"),
        1 => {}
        found => {
            return policy(format!(
                "a workflow has one verification.independent stage, and this one has {found}"
            ));
        }
    }
    let finalizers: Vec<&FlowStage> = stages
        .iter()
        .zip(kinds)
        .filter(|(_, kind)| **kind == StageKind::EvidenceFinalize)
        .map(|(stage, _)| stage)
        .collect();
    let [finalize] = finalizers.as_slice() else {
        return policy(format!(
            "evidence.finalize must require verification.passed, in exactly one evidence.finalize stage ({} found)",
            finalizers.len()
        ));
    };
    if !finalize
        .requires
        .iter()
        .any(|text| text.trim() == "verification.passed")
    {
        return policy("evidence.finalize must require verification.passed");
    }
    Ok(())
}

/// Fill in `deps`: `depends_on` as written, or the stage or parallel group listed before.
fn resolve_dependencies(
    planned: &mut [PlannedStage],
    resolve: &impl Fn(&str) -> Option<usize>,
) -> Result<(), FlowError> {
    // A parallel group is listed in one run, so "the group listed before" is well defined.
    let mut closed_groups: BTreeSet<String> = BTreeSet::new();
    let mut previous_step: Vec<usize> = Vec::new();
    let mut current_step: Vec<usize> = Vec::new();
    let mut current_group: Option<String> = None;
    let mut resolved = Vec::with_capacity(planned.len());

    for (position, stage) in planned.iter().enumerate() {
        let group = &stage.source.parallel_group;
        let continues = group.is_some() && *group == current_group;
        if !continues {
            if let Some(closed) = current_group.take() {
                closed_groups.insert(closed);
            }
            if let Some(name) = group {
                if closed_groups.contains(name) {
                    return policy(format!(
                        "parallel_group {name:?} must list its stages next to each other"
                    ));
                }
            }
            if !current_step.is_empty() {
                previous_step = std::mem::take(&mut current_step);
            }
            current_group.clone_from(group);
        }
        current_step.push(position);

        let deps = match &stage.source.depends_on {
            Some(names) => {
                let mut deps = Vec::new();
                for name in names {
                    let Some(dependency) = resolve(name) else {
                        return policy(format!(
                            "depends_on names {name:?}, which is not a stage (stage {:?})",
                            stage.id
                        ));
                    };
                    if dependency == position {
                        return policy(format!("stage {:?} depends on itself", stage.id));
                    }
                    if !deps.contains(&dependency) {
                        deps.push(dependency);
                    }
                }
                deps
            }
            None => previous_step.clone(),
        };
        resolved.push(deps);
    }
    for (stage, deps) in planned.iter_mut().zip(resolved) {
        stage.deps = deps;
    }
    Ok(())
}

/// Add [`IMPLICIT_RED_GATE_ID`] before the first code-changing stage, and make every
/// code-changing stage wait for it.
fn add_red_gate(planned: &mut Vec<PlannedStage>) -> Result<(), FlowError> {
    let order = topological_order(planned)?;
    let Some(first) = order
        .into_iter()
        .find(|index| planned[*index].kind.is_mutating())
    else {
        return Ok(());
    };
    let gate = PlannedStage {
        id: IMPLICIT_RED_GATE_ID.to_owned(),
        kind: StageKind::VerificationRed,
        source: FlowStage {
            id: IMPLICIT_RED_GATE_ID.to_owned(),
            uses: StageKind::VerificationRed.uses().to_owned(),
            ..FlowStage::default()
        },
        deps: planned[first].deps.clone(),
        when: Condition::Always,
        requires: Vec::new(),
        retry_to: None,
        max_attempts: 1,
        needs_approval: false,
        escalation: Escalation::Fail,
        implicit: true,
    };
    let shift = |index: &mut usize| {
        if *index >= first {
            *index += 1;
        }
    };
    for stage in planned.iter_mut() {
        stage.deps.iter_mut().for_each(shift);
        if let Some(target) = stage.retry_to.as_mut() {
            shift(target);
        }
    }
    planned.insert(first, gate);
    for stage in planned.iter_mut() {
        if stage.kind.is_mutating() && !stage.deps.contains(&first) {
            stage.deps.push(first);
        }
    }
    Ok(())
}

/// Kahn's algorithm, taking the lowest listing index first so the order is deterministic.
fn topological_order(planned: &[PlannedStage]) -> Result<Vec<usize>, FlowError> {
    let mut remaining: Vec<usize> = planned.iter().map(|stage| stage.deps.len()).collect();
    let mut placed = vec![false; planned.len()];
    let mut order = Vec::with_capacity(planned.len());

    while order.len() < planned.len() {
        let Some(next) = (0..planned.len()).find(|index| !placed[*index] && remaining[*index] == 0)
        else {
            let cycle: Vec<&str> = (0..planned.len())
                .filter(|index| !placed[*index])
                .map(|index| planned[index].id.as_str())
                .collect();
            return policy(format!(
                "depends_on forms a cycle through {}",
                cycle.join(", ")
            ));
        };
        placed[next] = true;
        order.push(next);
        for (index, stage) in planned.iter().enumerate() {
            if stage.deps.contains(&next) {
                remaining[index] -= 1;
            }
        }
    }
    Ok(order)
}

fn ancestors(planned: &[PlannedStage]) -> Result<Vec<BTreeSet<usize>>, FlowError> {
    let mut ancestors = vec![BTreeSet::new(); planned.len()];
    for index in topological_order(planned)? {
        let mut set = BTreeSet::new();
        for dependency in &planned[index].deps {
            set.insert(*dependency);
            set.extend(ancestors[*dependency].iter().copied());
        }
        ancestors[index] = set;
    }
    Ok(ancestors)
}

/// The checks that need the whole graph.
fn check_graph(flow: &Flow) -> Result<(), FlowError> {
    let stages = &flow.stages;
    let finalize = flow.finalize_index();
    let verify = stages
        .iter()
        .position(|stage| stage.kind == StageKind::VerificationIndependent)
        .unwrap_or_default();

    if stages[verify].when != Condition::Always {
        return policy(format!(
            "verification.independent cannot be skipped. Remove when from stage {:?}",
            stages[verify].id
        ));
    }
    if stages[finalize].when != Condition::Always {
        return policy("evidence.finalize is gated by requires: verification.passed, not by when");
    }
    if stages[finalize].retry_to.is_some() {
        return policy("evidence.finalize cannot use retry_to");
    }
    if !flow.runs_before(verify, finalize) {
        return policy("evidence.finalize must run after verification.independent");
    }
    if let Some(stage) =
        (0..stages.len()).find(|index| *index != finalize && !flow.runs_before(*index, finalize))
    {
        return policy(format!(
            "evidence.finalize must run after every other stage, and stage {:?} is not among its dependencies",
            stages[stage].id
        ));
    }

    for (index, stage) in stages.iter().enumerate() {
        if let Some(target) = stage.retry_to {
            if !flow.runs_before(target, index) {
                return policy(format!(
                    "retry_to {:?} must name a stage that runs before {:?}",
                    stages[target].id, stage.id
                ));
            }
        }
        if let Some(group) = &stage.source.parallel_group {
            if let Some(peer) = stages.iter().enumerate().find(|(other, peer)| {
                peer.source.parallel_group.as_ref() == Some(group)
                    && flow.runs_before(*other, index)
            }) {
                return policy(format!(
                    "stages in parallel_group {group:?} cannot depend on each other ({:?} and {:?})",
                    peer.1.id, stage.id
                ));
            }
        }
    }

    if flow.mutating {
        let red: Vec<usize> = (0..stages.len())
            .filter(|index| stages[*index].kind.confirms_red())
            .collect();
        for index in &red {
            if stages[*index].when != Condition::Always {
                return policy(format!(
                    "the RED check cannot be skipped in a workflow that changes code. Remove when from stage {:?}",
                    stages[*index].id
                ));
            }
        }
        for (index, stage) in stages.iter().enumerate() {
            if stage.kind.is_mutating() && !red.iter().any(|check| flow.runs_before(*check, index))
            {
                return policy(format!(
                    "stage {:?} ({}) changes code, so it must run after a tests.materialize or verification.red stage",
                    stage.id, stage.kind
                ));
            }
            if let Some(target) = stage.retry_to {
                if let Some(check) = red
                    .iter()
                    .find(|check| **check == target || flow.runs_before(target, **check))
                {
                    return policy(format!(
                        "retry_to {:?} from stage {:?} would run the RED check {:?} again after the code changed",
                        stages[target].id, stage.id, stages[*check].id
                    ));
                }
            }
        }
    }
    Ok(())
}
