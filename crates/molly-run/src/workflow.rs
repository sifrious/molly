//! The Milestone 1 workflow loader: a strict subset of the format in the December 6
//! handoff. Unknown keys are refused, and so is any workflow that would bypass the
//! mandatory policy: independent verification, local-only inference, and finalizing
//! only after verification passed.
//!
//! A workflow may set `runtime.durable`, `supervision` and the `when` of a stage, and
//! nothing reads them yet. MOLLY-FLOW (MME-9524) will.
//!
//! `workflow.v1` (contracts/wave0/schemas/workflow.schema.json) adds `runtime.inference`
//! values `claude` and `mixed`, `runtime.providers`, the stage types `route.select`,
//! `tarpit.baseline` and `tarpit.delta`, and a [`Profile`] on a stage: where its model comes
//! from, which tools it may use, which paths it may write, its token cap and its reply
//! schema. A file without any of that loads exactly as before, and `local-only` keeps every
//! rule it had.

use std::collections::HashMap;

use serde::Deserialize;

use crate::DEFAULT_REQUEST_TIMEOUT_S;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workflow {
    /// `workflow.v1` or absent. Required once any stage has a [`Profile`].
    #[serde(default)]
    pub schema_version: Option<String>,
    pub version: u32,
    pub name: String,
    pub runtime: Runtime,
    pub workspace: WorkspacePolicy,
    pub retrieval: Retrieval,
    pub stages: Vec<Stage>,
    pub supervision: Supervision,
    /// Optional attempt limits; absent means [`BudgetLimits::default`] (3 and 3).
    #[serde(default)]
    pub budget: Option<BudgetLimits>,
}

/// `budget: { attempts_per_task, attempts_per_fingerprint }`, each 1 to 10 (PHP's
/// `AttemptRefusal` rule). Absent keys of the block are refused: both are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetLimits {
    pub attempts_per_task: usize,
    pub attempts_per_fingerprint: usize,
}

impl Default for BudgetLimits {
    fn default() -> Self {
        Self {
            attempts_per_task: 3,
            attempts_per_fingerprint: 3,
        }
    }
}

/// What the run loop can execute. [`LoopCaps::today`] is the loop as it is before integration:
/// local Ollama only, the five original stage types and `verification.red`, no profiles, no routed
/// models.
#[derive(Debug, Clone, Copy)]
pub struct LoopCaps<'a> {
    pub stages: &'a [&'a str],
    pub inferences: &'a [Inference],
    /// Whether a stage may take its model from `route.json`.
    pub route: bool,
    /// Whether the loop enforces stage profiles (`write_paths`, `token_cap`, `tools`).
    pub profiles: bool,
}

impl LoopCaps<'static> {
    #[must_use]
    pub fn today() -> Self {
        Self {
            stages: &[
                "graph.retrieve",
                "verification.red",
                "agent.patch",
                "verification.independent",
                "agent.repair",
                "evidence.finalize",
            ],
            inferences: &[Inference::LocalOnly],
            route: false,
            profiles: false,
        }
    }
}

impl LoopCaps<'static> {
    /// The loop after wave 2: every stage type of `workflow.v1` (`route.select`,
    /// `tarpit.baseline` and `tarpit.delta` included), every inference mode, routed models and
    /// stage profiles. What it still does not run (a profile that names tools, a Claude patch
    /// stage without a route) setup refuses by name (`steps::unwired`).
    #[must_use]
    pub fn integrated() -> Self {
        Self {
            stages: KNOWN_STAGES,
            inferences: &[Inference::LocalOnly, Inference::Claude, Inference::Mixed],
            route: true,
            profiles: true,
        }
    }
}

/// PHP's `molly.max_file_bytes`: the default size limit of one file in a reply.
pub const DEFAULT_MAX_FILE_BYTES: usize = 65_536;

/// The largest `runtime.max_file_bytes` a workflow may ask for: 1 MiB.
pub const MAX_FILE_BYTES_CEILING: usize = 1_048_576;

/// The values of `when` the loop understands; any other text would silently never hold.
pub const WHEN_VALUES: &[&str] = &[
    "none",
    "always",
    "verification.failed",
    "verification.passed",
];

/// Stage types a `retry_to` may name (`next.rs` `retry_of`, plus `route.select`).
const RETRY_TARGETS: &[&str] = &["verification.independent", "agent.patch", "route.select"];

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Runtime {
    pub execution: String,
    pub inference: String,
    /// The providers this workflow may build. `None` stands for the default of its inference
    /// mode ([`Inference::default_providers`]); [`Workflow::providers`] resolves it.
    #[serde(default)]
    pub providers: Option<Vec<String>>,
    pub durable: bool,
    /// The largest file one reply may write (`workflow.v1` only). `None` stands for
    /// [`DEFAULT_MAX_FILE_BYTES`]; [`Workflow::max_file_bytes`] resolves it.
    #[serde(default)]
    pub max_file_bytes: Option<usize>,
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
    /// What this stage's model call may do. `None` stands for the stage as it was before
    /// `workflow.v1`; [`Stage::effective_profile`] gives the profile that stands in for it.
    #[serde(default)]
    pub profile: Option<Profile>,
}

/// The inference mode of a workflow (`runtime.inference`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Inference {
    /// Only Ollama, on a loopback http URL. No Claude provider is built.
    LocalOnly,
    /// Only Claude providers. No Ollama is needed.
    Claude,
    /// Ollama and Claude, chosen per attempt by `route.json`.
    Mixed,
}

impl Inference {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "local-only" => Some(Self::LocalOnly),
            "claude" => Some(Self::Claude),
            "mixed" => Some(Self::Mixed),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LocalOnly => "local-only",
            Self::Claude => "claude",
            Self::Mixed => "mixed",
        }
    }

    /// The providers a workflow builds when it lists none.
    #[must_use]
    pub fn default_providers(self) -> &'static [&'static str] {
        match self {
            Self::LocalOnly => &["ollama"],
            Self::Claude => &["claude-code"],
            Self::Mixed => &["ollama", "claude-code"],
        }
    }

    /// Whether this mode may build the provider `id` (`ollama`, `claude-code`, `anthropic-api`).
    #[must_use]
    pub fn allows_provider(self, id: &str) -> bool {
        match self {
            Self::LocalOnly => id == "ollama",
            Self::Claude => matches!(id, "claude-code" | "anthropic-api"),
            Self::Mixed => PROVIDERS.contains(&id),
        }
    }
}

const PROVIDERS: &[&str] = &["ollama", "claude-code", "anthropic-api"];

/// Where a stage's model comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelSource {
    /// From `route.json` for this attempt.
    Route,
    /// From `Stage.model`.
    Stage,
    /// The stage calls no model.
    None,
}

/// The reply schema a stage parses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum OutputSchema {
    /// Today's single-file code block.
    #[serde(rename = "molly.patch.v1")]
    Patch,
    /// R3's multi-file reply.
    #[serde(rename = "molly.multi_patch.v1")]
    MultiPatch,
    /// `TarpitReviewer::schema()`.
    #[serde(rename = "tarpit.review.v1")]
    TarpitReview,
    #[serde(rename = "none")]
    None,
}

/// Per attempt: a request that would pass either number is not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenCap {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
}

/// The token that stands for every authorized file in `write_paths`.
pub const AUTHORIZED_FILES: &str = "authorized_files";

/// The agent profile of one stage (`workflow.schema.json` `$defs/profile`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub model_source: ModelSource,
    /// Read-only Claude Code tools (`Read`, `Glob`, `Grep`) or `mcp__<server>__<tool>`.
    /// Molly applies every edit itself, so `Write`, `Edit`, `NotebookEdit` and `Bash` are refused.
    pub tools: Vec<String>,
    /// Globs the stage's output may change, or [`AUTHORIZED_FILES`]. Intersected with the
    /// task's authorized files; protected files are refused whatever is written here.
    pub write_paths: Vec<String>,
    #[serde(deserialize_with = "required_nullable")]
    pub token_cap: Option<TokenCap>,
    pub output_schema: OutputSchema,
}

/// A field the file must write, whose value may be `null`.
fn required_nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

impl Profile {
    /// The profile of a patch stage written before `workflow.v1`: its model is `Stage.model`,
    /// it gets no tools, it may change every authorized file, it has no cap, and it replies
    /// with one code block.
    #[must_use]
    pub fn legacy_patch() -> Self {
        Self {
            model_source: ModelSource::Stage,
            tools: Vec::new(),
            write_paths: vec![AUTHORIZED_FILES.to_owned()],
            token_cap: None,
            output_schema: OutputSchema::Patch,
        }
    }

    /// The profile of a stage that calls no model.
    #[must_use]
    pub fn deterministic() -> Self {
        Self {
            model_source: ModelSource::None,
            tools: Vec::new(),
            write_paths: Vec::new(),
            token_cap: None,
            output_schema: OutputSchema::None,
        }
    }

    /// Whether this stage's output may change `path`: the path has to be one of
    /// `authorized_files` and has to match a `write_paths` entry. Protected files are the
    /// caller's check; they are refused whatever this says.
    #[must_use]
    pub fn may_write(&self, path: &str, authorized_files: &[String]) -> bool {
        authorized_files.iter().any(|file| file == path)
            && self
                .write_paths
                .iter()
                .any(|entry| entry == AUTHORIZED_FILES || glob_matches(entry, path))
    }

    /// The authorized files this stage may change, in the order of `authorized_files`.
    #[must_use]
    pub fn writable<'a>(&self, authorized_files: &'a [String]) -> Vec<&'a str> {
        authorized_files
            .iter()
            .map(String::as_str)
            .filter(|path| self.may_write(path, authorized_files))
            .collect()
    }
}

/// A repository path glob: `*` matches within one segment, `**` matches any number of whole
/// segments (none included). Everything else matches itself.
#[must_use]
pub fn glob_matches(pattern: &str, path: &str) -> bool {
    let pattern: Vec<&str> = pattern.split('/').collect();
    let path: Vec<&str> = path.split('/').collect();
    segments_match(&pattern, &path)
}

/// Segment-wise match by dynamic programming over (pattern index, path index): time is
/// `pattern.len() * path.len()` however many `**` the pattern holds.
fn segments_match(pattern: &[&str], path: &[&str]) -> bool {
    let mut collapsed: Vec<&str> = Vec::with_capacity(pattern.len());
    for &segment in pattern {
        if !(segment == "**" && collapsed.last() == Some(&"**")) {
            collapsed.push(segment);
        }
    }
    let pattern = collapsed;
    // matches[j]: pattern[i..] matches path[j..], for the current i, filled from the end.
    let mut matches = vec![false; path.len() + 1];
    matches[path.len()] = true;
    for &segment in pattern.iter().rev() {
        let mut next = vec![false; path.len() + 1];
        if segment == "**" {
            let mut any = false;
            for j in (0..=path.len()).rev() {
                any |= matches[j];
                next[j] = any;
            }
        } else {
            for j in 0..path.len() {
                next[j] = matches[j + 1] && wildcard(segment, path[j]);
            }
        }
        matches = next;
    }
    matches[0]
}

/// `*` matches any run of characters (inside one segment, so never a `/`).
fn wildcard(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if p < pattern.len() && pattern[p] == text[t] {
            p += 1;
            t += 1;
        } else if let Some((star_p, star_t)) = star {
            p = star_p + 1;
            t = star_t + 1;
            star = Some((star_p, star_t + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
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
    "route.select",
    "tarpit.baseline",
    "tarpit.delta",
];

/// Stage types that never call a model: a profile on one has no tools, no write paths and
/// `model_source: none`.
const DETERMINISTIC_STAGES: &[&str] = &[
    "graph.retrieve",
    "verification.independent",
    "evidence.finalize",
    "route.select",
];

/// The only schema version a file may carry.
pub const SCHEMA_VERSION: &str = "workflow.v1";

/// Tools a profile may name without an MCP prefix. Molly writes files itself, so no tool
/// that writes (`Write`, `Edit`, `NotebookEdit`) or runs commands (`Bash`) is on the list.
const READ_ONLY_TOOLS: &[&str] = &["Read", "Glob", "Grep"];

impl Stage {
    /// This stage's profile: the one the file writes, else the one a stage of its type had
    /// before `workflow.v1` (`agent.patch` and `agent.repair` call the stage model with one
    /// code block, every other type is deterministic or, for the Tarpit stages, has no
    /// reply schema yet).
    #[must_use]
    pub fn effective_profile(&self) -> Profile {
        if let Some(profile) = &self.profile {
            return profile.clone();
        }
        match self.uses.as_str() {
            "agent.patch" | "agent.repair" => Profile::legacy_patch(),
            _ => Profile::deterministic(),
        }
    }
}

impl Workflow {
    /// The inference mode. `load_workflow` refuses any other value, so a loaded workflow
    /// always has one.
    #[must_use]
    pub fn inference(&self) -> Inference {
        Inference::parse(&self.runtime.inference).unwrap_or(Inference::LocalOnly)
    }

    /// The providers this workflow may build, in the order the file lists them or the
    /// default of its inference mode. `anthropic-api` may be in it: building it also needs
    /// molly-settings `usage.allow_metered`, or the run stops with `metered_not_allowed`.
    #[must_use]
    pub fn providers(&self) -> Vec<String> {
        match &self.runtime.providers {
            Some(listed) => listed.clone(),
            None => self
                .inference()
                .default_providers()
                .iter()
                .map(|id| (*id).to_owned())
                .collect(),
        }
    }

    /// True when a Claude provider may be built.
    #[must_use]
    pub fn uses_claude(&self) -> bool {
        self.providers().iter().any(|id| id != "ollama")
    }

    /// True when Ollama may be built, so a loopback URL has to be checked.
    #[must_use]
    pub fn uses_ollama(&self) -> bool {
        self.providers().iter().any(|id| id == "ollama")
    }

    /// True when `anthropic-api` is listed (the settings still have to allow it).
    #[must_use]
    pub fn lists_metered(&self) -> bool {
        self.providers().iter().any(|id| id == "anthropic-api")
    }

    /// Refuse a workflow the loop cannot run as written, before any run starts. Returns the
    /// named refusal `inference_not_wired:<mode>`, `stage_not_wired:<type>` or
    /// `profile_not_wired:<stage id>`; integration maps it to the "nothing ran" exit 1.
    ///
    /// # Errors
    ///
    /// The refusal code of the first feature `caps` does not list.
    pub fn require_supported(&self, caps: &LoopCaps<'_>) -> Result<(), String> {
        let inference = self.inference();
        if !caps.inferences.contains(&inference) {
            return Err(format!("inference_not_wired:{}", inference.as_str()));
        }
        if let Some(stage) = self
            .stages
            .iter()
            .find(|stage| !caps.stages.contains(&stage.uses.as_str()))
        {
            return Err(format!("stage_not_wired:{}", stage.uses));
        }
        for stage in &self.stages {
            let Some(profile) = &stage.profile else {
                continue;
            };
            let routed = profile.model_source == ModelSource::Route;
            if !caps.profiles || (routed && !caps.route) {
                return Err(format!("profile_not_wired:{}", stage.id));
            }
        }
        Ok(())
    }

    /// The profile of the first stage of type `uses` (see [`Stage::effective_profile`]).
    #[must_use]
    pub fn profile(&self, uses: &str) -> Option<Profile> {
        self.stage(uses).map(Stage::effective_profile)
    }

    /// The profile of the stage that writes the first candidate: `agent.patch`.
    #[must_use]
    pub fn patch_profile(&self) -> Profile {
        self.profile("agent.patch")
            .unwrap_or_else(Profile::legacy_patch)
    }

    /// The profile a repair attempt runs under: `agent.repair` when the workflow has the
    /// stage, else the patch profile.
    #[must_use]
    pub fn repair_profile(&self) -> Profile {
        self.profile("agent.repair")
            .unwrap_or_else(|| self.patch_profile())
    }

    /// True when the patch stage takes its model from `route.json` instead of `model`.
    #[must_use]
    pub fn patch_model_from_route(&self) -> bool {
        self.patch_profile().model_source == ModelSource::Route
    }

    /// The size limit of one file in a reply: `runtime.max_file_bytes` or 65536. R3's
    /// `reply::edits_within` takes it.
    #[must_use]
    pub fn max_file_bytes(&self) -> usize {
        self.runtime
            .max_file_bytes
            .unwrap_or(DEFAULT_MAX_FILE_BYTES)
    }

    /// The attempt limits: the file's `budget` or 3 and 3.
    #[must_use]
    pub fn budget_limits(&self) -> BudgetLimits {
        self.budget.unwrap_or_default()
    }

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

/// Parse and check a workflow under the rules the run loop enforces today: `local-only`
/// inference, the five original stage types and `verification.red`, no profiles, providers, `schema_version` or
/// `budget`. Anything `workflow.v1` adds is refused, as it was before it existed (the loop does
/// not enforce it yet; [`load_workflow_v1`] reads it for tests and integration).
///
/// # Errors
///
/// [`WorkflowError::Parse`] for bad YAML or unknown keys, [`WorkflowError::Policy`] for a
/// workflow that would bypass mandatory policy or uses a `workflow.v1` feature.
pub fn load_workflow(bytes: &[u8]) -> Result<Workflow, WorkflowError> {
    check_workflow(parse(bytes)?)
}

/// The Milestone 1 rules, shared by [`load_workflow`] and the MOLLY-FLOW projection in
/// [`crate::flow::project`], so a projected workflow meets the same checks as a file: the base
/// rules, and a refusal of everything only `workflow.v1` has.
pub(crate) fn check_workflow(workflow: Workflow) -> Result<Workflow, WorkflowError> {
    let workflow = check_rules(workflow, false)?;
    let refuse = |what: &str| {
        Err(WorkflowError::Policy(format!(
            "{what} needs the workflow.v1 loader; this run loop does not enforce it yet"
        )))
    };
    if workflow.inference() != Inference::LocalOnly {
        return refuse(&format!("inference {}", workflow.runtime.inference));
    }
    if workflow.schema_version.is_some() {
        return refuse("schema_version");
    }
    if workflow.runtime.providers.is_some() {
        return refuse("runtime.providers");
    }
    if workflow.budget.is_some() {
        return refuse("budget");
    }
    if workflow.runtime.max_file_bytes.is_some() {
        return refuse("runtime.max_file_bytes");
    }
    if let Some(stage) = workflow.stages.iter().find(|stage| stage.profile.is_some()) {
        return refuse(&format!("the profile of stage {:?}", stage.id));
    }
    if let Some(stage) = workflow
        .stages
        .iter()
        .find(|stage| !LoopCaps::today().stages.contains(&stage.uses.as_str()))
    {
        return Err(WorkflowError::Policy(format!(
            "unknown stage type {}",
            stage.uses
        )));
    }
    Ok(workflow)
}

/// Parse and check a `workflow.v1` file: everything [`load_workflow`] accepts plus the new
/// inference values, providers, stage types, profiles and budget. A loaded workflow still has
/// to pass [`Workflow::require_supported`] before the loop runs it.
///
/// # Errors
///
/// As [`load_workflow`], for the `workflow.v1` rules.
pub fn load_workflow_v1(bytes: &[u8]) -> Result<Workflow, WorkflowError> {
    check_rules(parse(bytes)?, true)
}

/// Read the YAML of a workflow; unknown keys are refused.
fn parse(bytes: &[u8]) -> Result<Workflow, WorkflowError> {
    serde_yaml::from_slice(bytes).map_err(|error| WorkflowError::Parse(error.to_string()))
}

/// The rules of a workflow file. `strict` adds the checks `workflow.v1` introduces on keys the
/// base loader already accepted (`when` values, `retry_to` target types, a model on a
/// deterministic stage), so the loop's loader refuses nothing it accepted before.
fn check_rules(mut workflow: Workflow, strict: bool) -> Result<Workflow, WorkflowError> {
    let policy = |message: &str| Err(WorkflowError::Policy(message.to_owned()));

    if workflow.version != 1 {
        return policy("only version 1 is supported");
    }
    let Some(inference) = Inference::parse(&workflow.runtime.inference) else {
        return policy("runtime must be native-rust with local-only inference");
    };
    if workflow.runtime.execution != "native-rust" {
        return policy("runtime must be native-rust with local-only inference");
    }
    check_providers(&workflow, inference)?;
    check_schema_version(&workflow)?;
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
        let routed = stage
            .profile
            .as_ref()
            .is_some_and(|profile| profile.model_source == ModelSource::Route);
        if !routed && stage.model.as_deref().is_none_or(str::is_empty) {
            return policy("agent.patch needs a local model");
        }
    }
    for stage in &workflow.stages {
        if let Some(profile) = &stage.profile {
            check_profile(stage, profile, inference)?;
        }
    }
    if let Some(problem) = red_problem(&workflow) {
        return Err(WorkflowError::Policy(problem));
    }

    if let Some(bytes) = workflow.runtime.max_file_bytes {
        if !(1..=MAX_FILE_BYTES_CEILING).contains(&bytes) {
            return Err(WorkflowError::Policy(format!(
                "runtime.max_file_bytes must be from 1 to {MAX_FILE_BYTES_CEILING}, not {bytes}"
            )));
        }
    }
    if let Some(budget) = workflow.budget {
        for (name, value) in [
            ("attempts_per_task", budget.attempts_per_task),
            ("attempts_per_fingerprint", budget.attempts_per_fingerprint),
        ] {
            if !(1..=10).contains(&value) {
                return Err(WorkflowError::Policy(format!(
                    "budget.{name} must be from 1 to 10, not {value}"
                )));
            }
        }
    }
    for stage in workflow.stages.iter().filter(|_| strict) {
        if DETERMINISTIC_STAGES.contains(&stage.uses.as_str())
            && stage
                .model
                .as_deref()
                .is_some_and(|model| !model.is_empty())
        {
            return Err(WorkflowError::Policy(format!(
                "stage {:?} never calls a model and carries no model",
                stage.id
            )));
        }
        if let Some(when) = &stage.when {
            if !WHEN_VALUES.contains(&when.as_str()) {
                return Err(WorkflowError::Policy(format!(
                    "stage {:?} when {when:?} is not one of {}",
                    stage.id,
                    WHEN_VALUES.join(", ")
                )));
            }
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
            let Some(target) = workflow.stage_by_id(retry_to) else {
                return Err(WorkflowError::Policy(format!(
                    "retry_to {retry_to:?} does not name a stage"
                )));
            };
            if strict && !RETRY_TARGETS.contains(&target.uses.as_str()) {
                return Err(WorkflowError::Policy(format!(
                    "retry_to {retry_to:?} names a {} stage; the loop retries only {}",
                    target.uses,
                    RETRY_TARGETS.join(", ")
                )));
            }
        }
    }

    Ok(workflow)
}

/// `runtime.providers`: not empty, no repeats, each one a known id the inference mode may build.
fn check_providers(workflow: &Workflow, inference: Inference) -> Result<(), WorkflowError> {
    let Some(listed) = &workflow.runtime.providers else {
        return Ok(());
    };
    let policy = |message: String| Err(WorkflowError::Policy(message));
    if listed.is_empty() {
        return policy("runtime.providers must list at least one provider".to_owned());
    }
    for (index, id) in listed.iter().enumerate() {
        if !PROVIDERS.contains(&id.as_str()) {
            return policy(format!("unknown provider {id:?}"));
        }
        if listed[..index].contains(id) {
            return policy(format!("provider {id:?} is listed twice"));
        }
        if !inference.allows_provider(id) {
            return policy(format!(
                "provider {id:?} is not allowed with {} inference",
                inference.as_str()
            ));
        }
    }
    Ok(())
}

/// `schema_version` is `workflow.v1` when present, and present when any stage has a profile.
fn check_schema_version(workflow: &Workflow) -> Result<(), WorkflowError> {
    match workflow.schema_version.as_deref() {
        Some(SCHEMA_VERSION) => Ok(()),
        Some(other) => Err(WorkflowError::Policy(format!(
            "schema_version must be {SCHEMA_VERSION}, not {other:?}"
        ))),
        None if workflow.stages.iter().any(|stage| stage.profile.is_some()) => {
            Err(WorkflowError::Policy(format!(
                "a workflow with a stage profile must carry schema_version: {SCHEMA_VERSION}"
            )))
        }
        None => Ok(()),
    }
}

/// The rules of `workflow.schema.json` `$defs/profile` and of the stage it sits on.
fn check_profile(
    stage: &Stage,
    profile: &Profile,
    inference: Inference,
) -> Result<(), WorkflowError> {
    let refuse = |message: &str| {
        Err(WorkflowError::Policy(format!(
            "stage {:?} profile: {message}",
            stage.id
        )))
    };
    if inference == Inference::LocalOnly && profile.model_source == ModelSource::Route {
        return refuse(
            "model_source route needs claude or mixed inference; local-only takes its model from the stage",
        );
    }
    if DETERMINISTIC_STAGES.contains(&stage.uses.as_str())
        && (profile.model_source != ModelSource::None
            || !profile.tools.is_empty()
            || !profile.write_paths.is_empty())
    {
        return refuse(
            "a stage that never calls a model has model_source none, no tools and no write paths",
        );
    }
    if DETERMINISTIC_STAGES.contains(&stage.uses.as_str())
        && stage
            .model
            .as_deref()
            .is_some_and(|model| !model.is_empty())
    {
        return refuse("a stage that never calls a model carries no model");
    }
    if matches!(stage.uses.as_str(), "agent.patch" | "agent.repair") {
        if profile.model_source == ModelSource::None {
            return refuse("a patch or repair stage takes its model from route or stage");
        }
        if !matches!(
            profile.output_schema,
            OutputSchema::Patch | OutputSchema::MultiPatch
        ) {
            return refuse(
                "a patch or repair stage replies with molly.patch.v1 or molly.multi_patch.v1",
            );
        }
    }
    if matches!(stage.uses.as_str(), "tarpit.baseline" | "tarpit.delta") {
        if !profile.write_paths.is_empty() {
            return refuse("a review stage writes nothing: write_paths must be empty");
        }
        if profile.model_source == ModelSource::None {
            return refuse("a review stage calls a model: model_source route or stage");
        }
    }
    if profile.model_source == ModelSource::Stage
        && stage.model.as_deref().is_none_or(str::is_empty)
    {
        return refuse("model_source stage needs a non-empty model on the stage");
    }
    if profile.model_source == ModelSource::None
        && (!profile.tools.is_empty()
            || profile.token_cap.is_some()
            || profile.output_schema != OutputSchema::None)
    {
        return refuse("model_source none means no tools, a null token_cap and output_schema none");
    }
    for (index, tool) in profile.tools.iter().enumerate() {
        if profile.tools[..index].contains(tool) {
            return refuse(&format!("tool {tool:?} is listed twice"));
        }
        if !is_allowed_tool(tool) {
            return refuse(&format!(
                "tool {tool:?} is not allowed: only Read, Glob, Grep and mcp__<server>__<tool> (Molly writes files itself)"
            ));
        }
    }
    for (index, entry) in profile.write_paths.iter().enumerate() {
        if profile.write_paths[..index].contains(entry) {
            return refuse(&format!("write path {entry:?} is listed twice"));
        }
        if entry != AUTHORIZED_FILES && !is_repo_glob(entry) {
            return refuse(&format!(
                "write path {entry:?} must be authorized_files or a repository glob"
            ));
        }
    }
    if let Some(cap) = profile.token_cap {
        if cap.prompt_tokens == 0 || cap.completion_tokens == 0 {
            return refuse("token_cap counts must be at least 1");
        }
    }
    Ok(())
}

/// MCP servers whose tools only read. A tool of any other server is refused: Molly writes
/// files itself, and a server's tool names say nothing about what it does.
const READ_ONLY_MCP_SERVERS: &[&str] = &["molly-engineering"];

/// `Read`, `Glob`, `Grep`, or `mcp__<server>__<tool>` of a read-only server, the tool named
/// exactly (`[A-Za-z0-9_]`, no `*`).
fn is_allowed_tool(tool: &str) -> bool {
    if READ_ONLY_TOOLS.contains(&tool) {
        return true;
    }
    let Some(rest) = tool.strip_prefix("mcp__") else {
        return false;
    };
    // The server name cannot hold `__`, so the first `__` ends it.
    let Some((server, name)) = rest.split_once("__") else {
        return false;
    };
    READ_ONLY_MCP_SERVERS.contains(&server)
        && !name.is_empty()
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// `common.schema.json#/$defs/repo_glob`: 1 to 500 characters, no empty, `.` or `..` segment,
/// no leading slash, no NUL; Molly also refuses backslashes and whitespace.
fn is_repo_glob(entry: &str) -> bool {
    !entry.is_empty()
        && entry.chars().count() <= 500
        && !entry.contains('\0')
        && !entry.contains('\\')
        && !entry.chars().any(char::is_whitespace)
        && entry
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}
