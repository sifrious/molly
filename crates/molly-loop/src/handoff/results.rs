//! The documents that the two checks outside the twelve steps hand over: the Tarpit review of a
//! change, and the verdict of the verifier.
//!
//! They have the envelope of a step output, `{"schema_version": 1, "record": {...}}`, and are
//! not entries of a run.

use super::{FieldError, SCHEMA_VERSION, SchemaVersion, read};
use molly_verify::{Request, Verdict};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// What the Tarpit check hands over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TarpitOutput {
    pub schema_version: SchemaVersion,
    pub record: TarpitReview,
}

/// A review of a change for needless complexity. It is advice, and it passes nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TarpitReview {
    /// How serious the worst finding is.
    pub severity: TarpitSeverity,
    /// The files that were reviewed.
    pub files: Vec<String>,
    /// The checks `A` to `G`, by letter.
    pub checks: BTreeMap<String, TarpitCheck>,
    pub findings: Vec<TarpitFinding>,
    pub structure: TarpitStructure,
}

/// How serious the worst finding of a review is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TarpitSeverity {
    /// There is no finding.
    None,
    Warning,
    Blocking,
}

/// How serious one finding is, from the least to the most.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum TarpitFindingSeverity {
    Warning,
    Blocking,
}

/// What one check of the review found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TarpitCheck {
    pub status: TarpitStatus,
    pub evidence: String,
}

/// Whether a check has findings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TarpitStatus {
    Clean,
    Findings,
}

/// One place that the review names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TarpitFinding {
    /// The letter of the check.
    pub code: String,
    pub classification: TarpitClassification,
    pub severity: TarpitFindingSeverity,
    pub path: String,
    pub line: u32,
    pub problem: String,
    pub recommendation: String,
    /// The structure observations that the finding cites, when it names any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observations: Option<Vec<String>>,
}

/// Whether the change needs the part that a finding names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TarpitClassification {
    Essential,
    Accidental,
    Pragmatic,
}

/// What the structure analyzer measured for the review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TarpitStructure {
    pub mode: TarpitMeasured,
    /// The digest of the files that were measured.
    pub scope_digest: String,
    /// How many observations the reviewer was given.
    pub observations: u32,
    /// How many were left out.
    pub omitted: u32,
    pub unmeasured_paths: Vec<String>,
    /// The observations that the findings cite.
    pub cited: Vec<String>,
    /// Why the measurement is not complete.
    pub reason: Option<String>,
    /// The name and version of the analyzer.
    pub analyzer: Option<String>,
}

/// How much of the change the structure analyzer measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TarpitMeasured {
    Measured,
    Partial,
    Unmeasured,
}

impl TarpitOutput {
    /// The document for a review of `files`, given as `{checks, findings, structure}`.
    ///
    /// # Errors
    /// Every field that the schema refuses.
    pub fn from_review(mut review: Value, files: &[String]) -> Result<Self, Vec<FieldError>> {
        review["files"] = json!(files);
        review["severity"] = json!(TarpitSeverity::None);
        let document = json!({"schema_version": SCHEMA_VERSION, "record": review});
        let mut output: Self = read(&document)?;
        let severities = output
            .record
            .findings
            .iter()
            .map(|finding| finding.severity);
        output.record.severity = match severities.max() {
            None => TarpitSeverity::None,
            Some(TarpitFindingSeverity::Warning) => TarpitSeverity::Warning,
            Some(TarpitFindingSeverity::Blocking) => TarpitSeverity::Blocking,
        };
        Ok(output)
    }
}

/// What the verifier hands over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerificationOutput {
    pub schema_version: SchemaVersion,
    pub record: Verification,
}

/// The verdict about a change, with the checks and commands behind it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Verification {
    /// The program that verified.
    pub verifier: String,
    pub version: String,
    pub task: String,
    /// The commit that the task started from, and the one that the change was made against.
    pub frozen_base: String,
    pub candidate_base: String,
    pub diff_sha256: String,
    pub outcome: VerificationOutcome,
    /// Why it did not pass.
    pub blockers: Vec<String>,
    /// What the outcome does not show.
    pub uncertainty: Vec<String>,
    pub isolation: VerificationIsolation,
    pub checks: Vec<VerificationCheck>,
    pub commands: Vec<VerificationCommand>,
}

/// How a verification ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VerificationOutcome {
    Pass,
    Fail,
    /// A person has to look at it.
    ReviewRequired,
    /// Nothing was verified.
    NotRun,
}

/// How the commands ran, and what that leaves open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerificationIsolation {
    /// The sandbox, or `limited` when there was none.
    pub mode: String,
    pub filesystem_read: String,
    pub filesystem_write: String,
    pub network: String,
    pub descendants: String,
    pub self_test: String,
    pub limits: VerificationLimits,
    /// Why no sandbox was used, or why no command ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The program that made the sandbox, when it is not the one of the system.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_exec: Option<String>,
}

/// The limits on the commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerificationLimits {
    /// Each enforced limit by name, such as `memory_mb`, with its maximum and method.
    pub enforced: BTreeMap<String, Value>,
    /// What nothing limits.
    pub open: Vec<String>,
}

/// One check of the verifier, such as `write_scope`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerificationCheck {
    pub check: String,
    pub result: VerificationResult,
    /// What the check looked at or refused. Each check has a form of its own.
    pub detail: Value,
}

/// How a check ended: `pass`, or the outcome that it gave the verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VerificationResult {
    #[serde(rename = "pass")]
    Pass,
    Fail,
    ReviewRequired,
    NotRun,
}

/// A command that the verifier ran, or could not start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerificationCommand {
    pub cmd: Vec<String>,
    pub timed_out: bool,
    /// `None` when the command did not start, or a signal ended it.
    pub exit_code: Option<i32>,
    /// Why it did not start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// `gate` for a command that checks the change and runs no test.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Whether a process left the process group of the command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escaped_group: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// What the environment of the command held.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdout_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stderr_sha256: Option<String>,
    /// The end of what it printed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdout_tail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stderr_tail: Option<String>,
    /// The line that shows that the command wanted the network.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network_denied: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_limit_exceeded: Option<VerificationExceeded>,
    /// Why the limits could not be watched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_watchdog_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sweep: Option<VerificationSweep>,
    /// The arguments that the verifier added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<Vec<String>>,
    /// The tests in the report of the command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cases: Option<Vec<VerificationCase>>,
}

/// The limit that ended a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerificationExceeded {
    pub limit: String,
    pub maximum: u64,
    pub observed: u64,
    pub unit: String,
}

/// The processes that a command left behind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerificationSweep {
    pub killed_outside_group: u64,
    pub killed_in_group: u64,
    pub left_running: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One test in the report of a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerificationCase {
    /// The class of a PHP test, or the package of a Go test.
    pub class: String,
    pub name: String,
    pub status: VerificationCaseStatus,
    pub file: Option<String>,
    /// The class of what was thrown.
    pub failure_class: Option<String>,
    pub message: Option<String>,
    pub duration_ms: Option<u64>,
}

/// How a test ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VerificationCaseStatus {
    Passed,
    Failed,
    Errored,
    Skipped,
    NotRun,
}

impl VerificationOutput {
    /// The document for the verdict about `request`.
    ///
    /// # Errors
    /// Every field that the schema refuses.
    pub fn from_verdict(verdict: &Verdict, request: &Request<'_>) -> Result<Self, Vec<FieldError>> {
        let record = verdict.to_json(request);
        read(&json!({"schema_version": SCHEMA_VERSION, "record": record}))
    }
}
