//! The YAML shape of a MOLLY-FLOW workflow (MME-9524).
//!
//! Every struct refuses unknown keys, so a misspelled safety setting is an error instead of a
//! silent default. The Milestone 1 format read by [`crate::workflow`] is a subset of this one:
//! a Milestone 1 file loads here unchanged.

use std::fmt;

use serde::{Deserialize, Deserializer};

/// The mandatory policy this build enforces. A workflow that names another one is refused.
pub const SUPPORTED_POLICY_VERSION: &str = "molly-policy-v1";

fn default_policy_version() -> String {
    SUPPORTED_POLICY_VERSION.to_owned()
}

/// A workflow file as written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowDefinition {
    pub version: u32,
    pub name: String,
    /// Omitted: [`SUPPORTED_POLICY_VERSION`].
    #[serde(default = "default_policy_version")]
    pub policy_version: String,
    pub runtime: Runtime,
    pub workspace: WorkspacePolicy,
    pub retrieval: Retrieval,
    #[serde(default)]
    pub budgets: Budgets,
    pub stages: Vec<FlowStage>,
    pub supervision: Supervision,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Runtime {
    pub execution: String,
    pub inference: String,
    #[serde(default)]
    pub durable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspacePolicy {
    pub isolation: String,
    pub protect_tests: bool,
    pub freeze_base_revision: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Retrieval {
    pub strategy: String,
    pub max_context_tokens: usize,
    pub require_provenance: bool,
}

/// Limits for a whole run. An omitted limit is not checked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budgets {
    pub max_tokens: Option<u64>,
    pub max_duration_s: Option<u64>,
    pub max_total_attempts: Option<usize>,
}

/// One stage as written.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowStage {
    pub id: String,
    pub uses: String,
    /// The stages that settle before this one. Omitted: the stage, or the whole parallel
    /// group, listed just before it. `[]` makes the stage a root.
    pub depends_on: Option<Vec<String>>,
    /// Ready stages with the same group are dispatched as one batch, in listing order.
    pub parallel_group: Option<String>,
    /// A condition for running the stage. When it does not hold, the stage is skipped.
    pub when: Option<String>,
    /// After this stage passes, run the named earlier stage and everything after it again.
    pub retry_to: Option<String>,
    /// How many times the stage may be dispatched. Omitted: 1.
    pub max_attempts: Option<usize>,
    /// Conditions that must hold before the stage runs. When one does not, the run fails.
    /// Written as one condition or a list.
    #[serde(default, deserialize_with = "one_or_many")]
    pub requires: Vec<String>,
    pub model: Option<String>,
    #[serde(default)]
    pub tools: Vec<String>,
    pub timeout_s: Option<u64>,
    /// Seconds allowed for one model request.
    pub request_timeout_s: Option<u64>,
    /// How long the local model stays loaded after a request: seconds, or -1 for forever.
    pub keep_alive: Option<i64>,
    /// Send one empty request before the first attempt (Milestone 1).
    pub warmup: Option<bool>,
    pub max_tokens: Option<u64>,
    /// Pause for a person's decision before each attempt.
    #[serde(default)]
    pub approval_required: bool,
    /// What a failure that nothing handles does to the run. Omitted: `fail`.
    pub escalation: Option<Escalation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Supervision {
    pub mode: String,
    #[serde(default)]
    pub report: Vec<String>,
    /// Stage ids that pause for a person's decision before each attempt.
    #[serde(default)]
    pub approval_before: Vec<String>,
}

/// What a stage failure that no `when: stage.<id>.failed` handles does to the run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Escalation {
    /// The run ends `Failed`.
    #[default]
    Fail,
    /// The run ends `Escalated`, for a person to pick up.
    Human,
}

fn one_or_many<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(String),
        Many(Vec<String>),
    }

    Ok(match OneOrMany::deserialize(deserializer)? {
        OneOrMany::One(condition) => vec![condition],
        OneOrMany::Many(conditions) => conditions,
    })
}

/// The stage types a workflow may use, by their `uses` name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StageKind {
    GraphRetrieve,
    AgentPlan,
    AgentResearch,
    AgentReview,
    AgentPatch,
    AgentRepair,
    TestsMaterialize,
    VerificationRed,
    VerificationIndependent,
    EvidenceFinalize,
}

impl StageKind {
    pub const ALL: [StageKind; 10] = [
        StageKind::GraphRetrieve,
        StageKind::AgentPlan,
        StageKind::AgentResearch,
        StageKind::AgentReview,
        StageKind::AgentPatch,
        StageKind::AgentRepair,
        StageKind::TestsMaterialize,
        StageKind::VerificationRed,
        StageKind::VerificationIndependent,
        StageKind::EvidenceFinalize,
    ];

    #[must_use]
    pub const fn uses(self) -> &'static str {
        match self {
            StageKind::GraphRetrieve => "graph.retrieve",
            StageKind::AgentPlan => "agent.plan",
            StageKind::AgentResearch => "agent.research",
            StageKind::AgentReview => "agent.review",
            StageKind::AgentPatch => "agent.patch",
            StageKind::AgentRepair => "agent.repair",
            StageKind::TestsMaterialize => "tests.materialize",
            StageKind::VerificationRed => "verification.red",
            StageKind::VerificationIndependent => "verification.independent",
            StageKind::EvidenceFinalize => "evidence.finalize",
        }
    }

    #[must_use]
    pub fn from_uses(uses: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.uses() == uses)
    }

    /// `agent.patch` and `agent.repair` change code. A workflow with one of them needs a
    /// confirmed RED first.
    #[must_use]
    pub const fn is_mutating(self) -> bool {
        matches!(self, StageKind::AgentPatch | StageKind::AgentRepair)
    }

    /// Stages that send requests to a local model.
    #[must_use]
    pub const fn is_model(self) -> bool {
        matches!(
            self,
            StageKind::AgentPlan
                | StageKind::AgentResearch
                | StageKind::AgentReview
                | StageKind::AgentPatch
                | StageKind::AgentRepair
        )
    }

    /// Stages whose `RedConfirmed` report counts as a meaningful RED.
    #[must_use]
    pub const fn confirms_red(self) -> bool {
        matches!(
            self,
            StageKind::TestsMaterialize | StageKind::VerificationRed
        )
    }

    /// A verdict stage's failure is a result that later stages branch on. It is not retried
    /// and does not end the run by itself.
    #[must_use]
    pub const fn is_verdict(self) -> bool {
        matches!(
            self,
            StageKind::VerificationRed | StageKind::VerificationIndependent
        )
    }
}

impl fmt::Display for StageKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.uses())
    }
}

/// A typed `when` or `requires` condition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Condition {
    Always,
    /// The last independent verification reported GREEN with a verdict digest.
    VerificationPassed,
    /// The last independent verification did not report GREEN.
    VerificationFailed,
    /// A RED check confirmed that the tests fail for the reason the task describes.
    RedMeaningful,
    /// A code-changing stage reported a non-empty diff.
    DiffNonEmpty,
    StagePassed(String),
    StageFailed(String),
}

impl Condition {
    /// Parse one condition.
    ///
    /// # Errors
    ///
    /// Returns a message naming the text and the accepted forms when it is not a condition.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let parsed = match text {
            "always" => Some(Condition::Always),
            "verification.passed" => Some(Condition::VerificationPassed),
            "verification.failed" => Some(Condition::VerificationFailed),
            "red.meaningful" => Some(Condition::RedMeaningful),
            "diff.non_empty" => Some(Condition::DiffNonEmpty),
            _ => text
                .strip_prefix("stage.")
                .and_then(|rest| rest.rsplit_once('.'))
                .filter(|(id, _)| is_stage_id(id))
                .and_then(|(id, state)| match state {
                    "passed" => Some(Condition::StagePassed(id.to_owned())),
                    "failed" => Some(Condition::StageFailed(id.to_owned())),
                    _ => None,
                }),
        };

        parsed.ok_or_else(|| {
            format!(
                "unknown condition {text:?}. Use always, verification.passed, verification.failed, red.meaningful, diff.non_empty, stage.<id>.passed or stage.<id>.failed"
            )
        })
    }

    /// The stage id this condition reads, if it reads one.
    #[must_use]
    pub fn stage(&self) -> Option<&str> {
        match self {
            Condition::StagePassed(id) | Condition::StageFailed(id) => Some(id),
            _ => None,
        }
    }
}

impl fmt::Display for Condition {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Condition::Always => formatter.write_str("always"),
            Condition::VerificationPassed => formatter.write_str("verification.passed"),
            Condition::VerificationFailed => formatter.write_str("verification.failed"),
            Condition::RedMeaningful => formatter.write_str("red.meaningful"),
            Condition::DiffNonEmpty => formatter.write_str("diff.non_empty"),
            Condition::StagePassed(id) => write!(formatter, "stage.{id}.passed"),
            Condition::StageFailed(id) => write!(formatter, "stage.{id}.failed"),
        }
    }
}

/// A stage id, `retry_to`, `depends_on` entry or group name: non-empty ASCII `[A-Za-z0-9_-]`.
#[must_use]
pub fn is_stage_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// Stage ids compare after trimming and ASCII case folding, as in Milestone 1.
#[must_use]
pub fn normalize_stage_id(id: &str) -> String {
    id.trim().to_ascii_lowercase()
}
