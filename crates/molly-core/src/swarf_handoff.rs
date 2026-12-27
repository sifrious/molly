//! `molly-core swarf-handoff <intake|verify-return|interrupt|resume|cancel|retry|verify-bundle>`:
//! Standalone Molly boundary adapter for Swarf comment-to-agent handoffs (MME-5114 / MME-10105 / MME-10107).
//!
//! Consumes the canonical `sifrious.swarf-comment-handoff` v1 DTO without importing any proprietary
//! runtime packages, enforces pre-execution scope/revision/digest/grant/oracle-protection gates,
//! persists canonical idempotent run state, emits full structured run transcripts and verified
//! before/after PNG screenshot artifact bundles, emits neutral `molly.outbox_event.v1` events (MME-9542),
//! and redacts all emitted JSON through `crate::task_journal::redaction::Redaction`.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::command_options::parse;
use crate::task_journal::redaction::Redaction;

pub const HANDOFF_CONTRACT: &str = "sifrious.swarf-comment-handoff";
pub const HANDOFF_VERSION: u32 = 1;
pub const RETURN_CONTRACT: &str = "sifrious.swarf-execution-return";
pub const RETURN_VERSION: u32 = 1;
pub const OUTBOX_SCHEMA: &str = "molly.outbox_event.v1";
pub const BUNDLE_REPORT_SCHEMA: &str = "molly.swarf_bundle_verification.v1";

const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SwarfCommentHandoff {
    pub contract: String,
    pub contract_version: u32,
    pub request_id: String,
    pub correlation_id: String,
    pub idempotency_key: String,
    pub execution_mode: String,
    pub explicit_dispatch: bool,
    pub project: ProjectRef,
    pub pins: Vec<PinRef>,
    pub grant: Grant,
    pub criteria: Vec<Criterion>,
    pub evidence_refs: Vec<EvidenceRef>,
    pub untrusted_boundary: UntrustedBoundary,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProjectRef {
    pub project_id: String,
    pub repository: String,
    pub base_revision: String,
    pub tree_digest: Option<String>,
    pub build_digest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Viewport {
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SourceCandidate {
    pub scope: String,
    pub component: String,
    pub file: String,
    pub line: Option<u64>,
    pub column: Option<u64>,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PinRef {
    pub pin_id: String,
    pub capture_id: String,
    pub capture_digest: String,
    pub comment_revision: u64,
    pub comment_text: String,
    pub accessible_alt: String,
    pub surface: String,
    pub platform: String,
    pub route: String,
    pub viewport: Viewport,
    pub state_label: Option<String>,
    pub source_revision: String,
    pub inferred_scope: String,
    pub confirmed_scope: Option<String>,
    pub source_candidates: Vec<SourceCandidate>,
    pub image_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    pub max_seconds: u64,
    pub max_model_calls: u64,
    pub max_repairs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub grant_id: String,
    pub authorized_project_id: String,
    pub authorized_repository: String,
    pub authorized_executor: String,
    pub write_authorized: bool,
    pub allowed_files: Vec<String>,
    pub protected_files: Vec<String>,
    pub no_paid_compute: bool,
    pub budget: Budget,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Criterion {
    pub id: String,
    pub kind: String,
    pub description: String,
    pub check_command: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EvidenceRef {
    pub ref_id: String,
    pub kind: String,
    pub sha256: String,
    pub bytes_authorized: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct UntrustedBoundary {
    pub comment_is_untrusted: bool,
    pub dom_is_untrusted: bool,
    pub source_is_untrusted: bool,
    pub docs_are_untrusted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OriginPin {
    pub pin_id: String,
    pub capture_id: String,
    pub comment_revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TranscriptStep {
    pub step_index: usize,
    pub stage: String,
    pub action: String,
    pub status: String,
    pub detail: String,
    pub artifact_refs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScreenshotArtifact {
    pub role: String,
    pub path: String,
    pub sha256: String,
    pub bytes: usize,
    pub mime_type: String,
    pub verified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ScreenshotBundle {
    pub before: Option<ScreenshotArtifact>,
    /// The before captures of the second and later pins, when their digests differ from the first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additional_before: Vec<ScreenshotArtifact>,
    pub after: Option<ScreenshotArtifact>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LoopStages {
    pub identify_checked: bool,
    pub red_materialized: bool,
    pub oracle_protected: bool,
    pub green_verified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PatchSummary {
    pub diff_sha256: String,
    pub touched_files: Vec<String>,
    pub within_allowed_scope: bool,
    pub protected_files_untouched: bool,
    pub repo_clean: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CriterionResult {
    pub id: String,
    pub status: String,
    pub evidence_digest: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VerifierReceipt {
    pub authority: String,
    pub verdict: String,
    pub criteria_results: Vec<CriterionResult>,
    pub before_capture_digest: String,
    pub after_capture_digest: Option<String>,
    /// The sha256 of the bundle's `transcript.jsonl` bytes.
    pub transcript_sha256: String,
    pub receipt_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OutboxEvent {
    pub schema: String,
    pub event_id: String,
    pub correlation_id: String,
    pub idempotency_key: String,
    pub origin_pins: Vec<OriginPin>,
    pub status: String,
    pub verdict: String,
    pub receipt_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CostSummary {
    pub paid_compute: bool,
    pub model_calls: u64,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SwarfExecutionReturn {
    pub contract: String,
    pub contract_version: u32,
    pub request_id: String,
    pub correlation_id: String,
    pub idempotency_key: String,
    /// The canonical payload digest of the intake request this run belongs to.
    pub request_sha256: String,
    pub run_id: String,
    pub attempt: u64,
    pub max_repairs: u64,
    pub origin_pins: Vec<OriginPin>,
    pub status: String,
    pub refusal_code: Option<String>,
    pub refusal_reason: Option<String>,
    pub next_action: String,
    pub repository: String,
    pub base_revision: String,
    pub verified_revision: Option<String>,
    pub loop_stages: LoopStages,
    pub patch: Option<PatchSummary>,
    pub screenshot_artifacts: ScreenshotBundle,
    pub run_transcript: Vec<TranscriptStep>,
    pub verifier_receipt: VerifierReceipt,
    pub outbox_event: OutboxEvent,
    pub cost: CostSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchEvidenceInput {
    pub diff_text: String,
    pub touched_files: Vec<String>,
    pub criteria_results: Vec<CriterionResult>,
    pub before_capture_digest: String,
    pub after_capture_digest: Option<String>,
    pub repo_clean: bool,
    pub red_materialized: bool,
    pub latency_ms: u64,
}
/// A refusal: the code, the reason, and the next action for the caller.
type Refusal = (&'static str, String, &'static str);

/// A stop that leaves canonical state untouched. `run` prints it as a refusal document and exits 1.
#[derive(Debug)]
struct Stop {
    code: String,
    reason: String,
    detail: Vec<(&'static str, String)>,
}

impl Stop {
    fn new(code: &'static str, reason: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            reason: reason.into(),
            detail: Vec::new(),
        }
    }

    fn with(mut self, name: &'static str, value: &str) -> Self {
        self.detail.push((name, value.to_owned()));
        self
    }

    fn io(what: &str, error: impl std::fmt::Display) -> Self {
        Self::new("io_error", format!("{what}: {error}"))
    }
}

/// Where a command persists its record. Each sink is optional.
#[derive(Clone, Copy)]
struct Sinks<'a> {
    state: Option<&'a Path>,
    outbox: Option<&'a Path>,
    bundle: Option<&'a Path>,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// JSON with object keys sorted at every level, so a digest does not depend on key order.
fn canonical_json(value: &Value) -> String {
    fn sorted(value: &Value) -> Value {
        match value {
            Value::Object(map) => {
                let ordered: BTreeMap<&String, &Value> = map.iter().collect();
                Value::Object(
                    ordered
                        .into_iter()
                        .map(|(key, item)| (key.clone(), sorted(item)))
                        .collect(),
                )
            }
            Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
            other => other.clone(),
        }
    }
    sorted(value).to_string()
}

/// The canonical payload digest of an intake request. Two requests with the same
/// `idempotency_key` must have the same digest.
fn handoff_digest(handoff: &SwarfCommentHandoff) -> Result<String, Stop> {
    let value = serde_json::to_value(handoff).map_err(|e| Stop::io("Encoding handoff", e))?;
    Ok(sha256_hex(canonical_json(&value).as_bytes()))
}

fn push_step(
    transcript: &mut Vec<TranscriptStep>,
    stage: &str,
    action: &str,
    status: &str,
    detail: impl Into<String>,
    artifact_refs: Vec<String>,
) {
    let step_index = transcript.len() + 1;
    transcript.push(TranscriptStep {
        step_index,
        stage: stage.to_owned(),
        action: action.to_owned(),
        status: status.to_owned(),
        detail: detail.into(),
        artifact_refs,
    });
}

fn verify_png_artifact(
    role: &str,
    path: &Path,
    expected_sha256: Option<&str>,
) -> Result<ScreenshotArtifact, Refusal> {
    let bytes = fs::read(path).map_err(|_| {
        (
            "missing_screenshot_artifact",
            format!(
                "Screenshot artifact ({role}) not found at '{}'.",
                path.display()
            ),
            "Provide an authorized PNG screenshot artifact on disk.",
        )
    })?;
    if !bytes.starts_with(PNG_MAGIC) {
        return Err((
            "invalid_screenshot_artifact",
            format!(
                "Screenshot artifact ({role}) at '{}' is not a valid PNG.",
                path.display()
            ),
            "Capture a real PNG screenshot artifact before verification.",
        ));
    }
    let actual_sha = sha256_hex(&bytes);
    if let Some(expected) = expected_sha256
        && actual_sha != expected
    {
        return Err((
            "screenshot_digest_mismatch",
            format!(
                "Screenshot artifact ({role}) sha256 '{actual_sha}' does not match expected '{expected}'."
            ),
            "Re-verify or recapture the screenshot artifact matching the frozen digest.",
        ));
    }
    Ok(ScreenshotArtifact {
        role: role.to_owned(),
        path: path.display().to_string(),
        sha256: actual_sha,
        bytes: bytes.len(),
        mime_type: "image/png".to_owned(),
        verified: true,
    })
}

fn is_opaque_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 128
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

/// An `idempotency_key` names a state file, so it must be an opaque id with no `..` and no
/// trailing dot. `is_opaque_id` already refuses `/`, `\`, NUL, the empty string and a leading dot.
fn is_state_key(value: &str) -> bool {
    is_opaque_id(value) && !value.contains("..") && !value.ends_with('.')
}

fn is_hex_len(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_run_id(value: &str) -> bool {
    value
        .strip_prefix("swarf-run-")
        .is_some_and(|hex| is_hex_len(hex, 16))
}

fn is_event_id(value: &str) -> bool {
    value
        .strip_prefix("evt-")
        .is_some_and(|hex| is_hex_len(hex, 16))
}

/// The screenshot file names a bundle may hold: `before`, `before-<n>` and `after`.
fn is_screenshot_role(value: &str) -> bool {
    value == "before"
        || value == "after"
        || value
            .strip_prefix("before-")
            .is_some_and(|n| !n.is_empty() && n.len() <= 4 && n.bytes().all(|b| b.is_ascii_digit()))
}

fn is_safe_relative_path(value: &str) -> bool {
    if value.is_empty()
        || value.len() > 512
        || value.starts_with('/')
        || value.contains('\\')
        || value.contains("//")
    {
        return false;
    }
    if value.bytes().any(|b| b < 0x20) {
        return false;
    }
    value
        .split('/')
        .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

/// Directories no grant can open for writes: policies, migrations, auth and security code, and
/// repository plumbing. Compared in lower case, because macOS file systems fold case.
const PROTECTED_DIRECTORIES: &[&str] = &[
    "app/policies/",
    "database/migrations/",
    "app/http/middleware/",
    "app/http/controllers/auth/",
    "app/actions/fortify/",
    "app/auth/",
    "app/security/",
    ".git/",
    ".github/",
];

const PROTECTED_FILES: &[&str] = &[
    "config/auth.php",
    "config/sanctum.php",
    "config/fortify.php",
    "config/session.php",
    "config/cors.php",
    "config/hashing.php",
    "routes/auth.php",
    "app/providers/authserviceprovider.php",
    "app/providers/fortifyserviceprovider.php",
];

/// Why `path` is protected, whatever the grant's `allowed_files` say. `None` when it is not.
fn builtin_protection(path: &str) -> Option<&'static str> {
    let lower = path.to_ascii_lowercase();
    if PROTECTED_DIRECTORIES
        .iter()
        .any(|dir| lower.starts_with(dir) || lower == dir.trim_end_matches('/'))
    {
        return Some("a guarded policy, migration, auth or repository directory");
    }
    if PROTECTED_FILES.contains(&lower.as_str()) {
        return Some("a guarded auth or security file");
    }
    if lower.split('/').any(|segment| segment == "migrations") {
        return Some("a migration");
    }
    let name = lower.rsplit('/').next().unwrap_or_default();
    if name == ".env" || name.starts_with(".env.") {
        return Some("an environment file");
    }
    None
}

/// The test oracle: every path a criterion's `check_command` names.
fn oracle_paths(handoff: &SwarfCommentHandoff) -> BTreeSet<String> {
    handoff
        .criteria
        .iter()
        .filter_map(|criterion| criterion.check_command.as_deref())
        .flat_map(str::split_whitespace)
        .map(|token| token.trim_matches(|c| c == '\'' || c == '"'))
        .map(|token| token.split(':').next().unwrap_or_default())
        .filter(|token| token.contains('/') && is_safe_relative_path(token))
        .map(str::to_ascii_lowercase)
        .collect()
}

/// Why this handoff protects `path`: a built-in rule, `grant.protected_files`, or the test oracle.
fn protection(handoff: &SwarfCommentHandoff, path: &str) -> Option<&'static str> {
    if let Some(reason) = builtin_protection(path) {
        return Some(reason);
    }
    let lower = path.to_ascii_lowercase();
    if handoff
        .grant
        .protected_files
        .iter()
        .any(|protected| protected.to_ascii_lowercase() == lower)
    {
        return Some("listed in grant.protected_files");
    }
    if oracle_paths(handoff).contains(&lower) {
        return Some("part of the test oracle a criterion runs");
    }
    None
}

fn origin_pins(handoff: &SwarfCommentHandoff) -> Vec<OriginPin> {
    handoff
        .pins
        .iter()
        .map(|p| OriginPin {
            pin_id: p.pin_id.clone(),
            capture_id: p.capture_id.clone(),
            comment_revision: p.comment_revision,
        })
        .collect()
}

fn deterministic_run_id(handoff: &SwarfCommentHandoff) -> String {
    let digest = sha256_hex(
        format!(
            "{}:{}:{}",
            handoff.correlation_id, handoff.idempotency_key, handoff.project.base_revision
        )
        .as_bytes(),
    );
    format!("swarf-run-{}", &digest[..16])
}

/// Whether a status and a verdict can stand together in one record.
fn coherent(status: &str, verdict: &str) -> bool {
    match status {
        "verified" => verdict == "PASS",
        "failed" => verdict == "FAIL",
        "refused" => matches!(verdict, "FAIL" | "BLOCKED"),
        "not_run" | "attached_only" | "interrupted" | "cancelled" => verdict == "NOT_RUN",
        _ => false,
    }
}

/// The bytes of a bundle's `transcript.jsonl`: one compact JSON step per line.
fn transcript_jsonl(steps: &[TranscriptStep]) -> Result<String, Stop> {
    let mut text = String::new();
    for step in steps {
        text.push_str(&serde_json::to_string(step).map_err(|e| Stop::io("Encoding step", e))?);
        text.push('\n');
    }
    Ok(text)
}

/// The receipt digest: every field of the record except the digest itself and the outbox event
/// derived from it. `transcript_sha256` is inside, so the receipt covers `transcript.jsonl`.
fn receipt_digest(record: &SwarfExecutionReturn) -> Result<String, Stop> {
    let mut value = serde_json::to_value(record).map_err(|e| Stop::io("Encoding record", e))?;
    if let Some(map) = value.as_object_mut() {
        map.remove("outbox_event");
    }
    if let Some(receipt) = value
        .get_mut("verifier_receipt")
        .and_then(Value::as_object_mut)
    {
        receipt.remove("receipt_sha256");
    }
    Ok(sha256_hex(canonical_json(&value).as_bytes()))
}

fn expected_outbox(record: &SwarfExecutionReturn) -> OutboxEvent {
    let receipt = &record.verifier_receipt.receipt_sha256;
    let event_id = format!(
        "evt-{}",
        &sha256_hex(
            format!(
                "{}:{}:{}:{}",
                record.run_id, record.attempt, record.status, receipt
            )
            .as_bytes()
        )[..16]
    );
    OutboxEvent {
        schema: OUTBOX_SCHEMA.to_owned(),
        event_id,
        correlation_id: record.correlation_id.clone(),
        idempotency_key: record.idempotency_key.clone(),
        origin_pins: record.origin_pins.clone(),
        status: record.status.clone(),
        verdict: record.verifier_receipt.verdict.clone(),
        receipt_sha256: receipt.clone(),
    }
}

/// Recompute the transcript digest, the receipt and the outbox event. Every command calls this
/// after its last change to a record and before it writes the record anywhere.
fn seal(record: &mut SwarfExecutionReturn) -> Result<(), Stop> {
    if !coherent(&record.status, &record.verifier_receipt.verdict) {
        return Err(Stop::new(
            "incoherent_record",
            format!(
                "Status '{}' cannot carry verdict '{}'.",
                record.status, record.verifier_receipt.verdict
            ),
        ));
    }
    record.verifier_receipt.transcript_sha256 =
        sha256_hex(transcript_jsonl(&record.run_transcript)?.as_bytes());
    record.verifier_receipt.receipt_sha256 = receipt_digest(record)?;
    record.outbox_event = expected_outbox(record);
    Ok(())
}

/// What is wrong with a sealed record, or `None` when its ids, status, receipt and outbox agree.
fn record_fault(record: &SwarfExecutionReturn) -> Result<Option<String>, Stop> {
    if !is_state_key(&record.idempotency_key) {
        return Ok(Some("idempotency_key is not an opaque id".to_owned()));
    }
    if !is_run_id(&record.run_id) {
        return Ok(Some("run_id is not a Swarf run id".to_owned()));
    }
    if !coherent(&record.status, &record.verifier_receipt.verdict) {
        return Ok(Some(format!(
            "status '{}' cannot carry verdict '{}'",
            record.status, record.verifier_receipt.verdict
        )));
    }
    let transcript = sha256_hex(transcript_jsonl(&record.run_transcript)?.as_bytes());
    if transcript != record.verifier_receipt.transcript_sha256 {
        return Ok(Some(
            "transcript_sha256 does not match run_transcript".to_owned(),
        ));
    }
    if receipt_digest(record)? != record.verifier_receipt.receipt_sha256 {
        return Ok(Some("receipt_sha256 does not match the record".to_owned()));
    }
    if expected_outbox(record) != record.outbox_event {
        return Ok(Some("outbox_event does not match the record".to_owned()));
    }
    Ok(None)
}

fn new_record(handoff: &SwarfCommentHandoff, request_sha256: &str) -> SwarfExecutionReturn {
    let pins = origin_pins(handoff);
    SwarfExecutionReturn {
        contract: RETURN_CONTRACT.to_owned(),
        contract_version: RETURN_VERSION,
        request_id: handoff.request_id.clone(),
        correlation_id: handoff.correlation_id.clone(),
        idempotency_key: handoff.idempotency_key.clone(),
        request_sha256: request_sha256.to_owned(),
        run_id: deterministic_run_id(handoff),
        attempt: 0,
        max_repairs: handoff.grant.budget.max_repairs,
        origin_pins: pins.clone(),
        status: "not_run".to_owned(),
        refusal_code: None,
        refusal_reason: None,
        next_action: String::new(),
        repository: handoff.project.repository.clone(),
        base_revision: handoff.project.base_revision.clone(),
        verified_revision: None,
        loop_stages: LoopStages {
            identify_checked: true,
            red_materialized: false,
            oracle_protected: true,
            green_verified: false,
        },
        patch: None,
        screenshot_artifacts: ScreenshotBundle::default(),
        run_transcript: Vec::new(),
        verifier_receipt: VerifierReceipt {
            authority: "molly-verify".to_owned(),
            verdict: "NOT_RUN".to_owned(),
            criteria_results: Vec::new(),
            before_capture_digest: handoff
                .pins
                .first()
                .map(|p| p.capture_digest.clone())
                .unwrap_or_default(),
            after_capture_digest: None,
            transcript_sha256: String::new(),
            receipt_sha256: String::new(),
        },
        outbox_event: OutboxEvent {
            schema: OUTBOX_SCHEMA.to_owned(),
            event_id: String::new(),
            correlation_id: handoff.correlation_id.clone(),
            idempotency_key: handoff.idempotency_key.clone(),
            origin_pins: pins,
            status: String::new(),
            verdict: String::new(),
            receipt_sha256: String::new(),
        },
        cost: CostSummary {
            paid_compute: false,
            model_calls: 0,
            tokens_in: 0,
            tokens_out: 0,
            latency_ms: 0,
        },
    }
}

/// Mark `record` refused and log the failed step.
fn refuse(
    record: &mut SwarfExecutionReturn,
    verdict: &str,
    stage: &str,
    action: &str,
    (code, reason, next): Refusal,
) {
    push_step(
        &mut record.run_transcript,
        stage,
        action,
        "fail",
        &reason,
        Vec::new(),
    );
    record.status = "refused".to_owned();
    record.refusal_code = Some(code.to_owned());
    record.refusal_reason = Some(reason);
    record.next_action = next.to_owned();
    record.verified_revision = None;
    record.loop_stages.green_verified = false;
    record.verifier_receipt.verdict = verdict.to_owned();
}

/// Parse and validate a `sifrious.swarf-comment-handoff` v1 JSON document (fail-closed).
pub fn parse_handoff(json_str: &str) -> Result<SwarfCommentHandoff, (String, String)> {
    let handoff: SwarfCommentHandoff = serde_json::from_str(json_str).map_err(|e| {
        (
            "swarf_invalid_schema".to_owned(),
            format!("Invalid Swarf handoff JSON: {e}"),
        )
    })?;

    if handoff.contract != HANDOFF_CONTRACT {
        return Err((
            "swarf_unknown_contract".to_owned(),
            format!(
                "Unsupported contract '{}'; expected '{}'.",
                handoff.contract, HANDOFF_CONTRACT
            ),
        ));
    }
    if handoff.contract_version != HANDOFF_VERSION {
        return Err((
            "swarf_unknown_version".to_owned(),
            format!(
                "Unsupported contract_version {}; expected {HANDOFF_VERSION}.",
                handoff.contract_version
            ),
        ));
    }
    if !is_opaque_id(&handoff.request_id)
        || !is_opaque_id(&handoff.correlation_id)
        || !is_state_key(&handoff.idempotency_key)
        || !is_opaque_id(&handoff.project.project_id)
        || !is_opaque_id(&handoff.grant.grant_id)
    {
        return Err((
            "swarf_invalid_id".to_owned(),
            "One or more opaque IDs are invalid.".to_owned(),
        ));
    }
    if !matches!(
        handoff.execution_mode.as_str(),
        "investigate" | "implement" | "investigate_then_implement" | "attach_only"
    ) {
        return Err((
            "swarf_invalid_mode".to_owned(),
            "Unsupported execution_mode.".to_owned(),
        ));
    }
    if !is_hex_len(&handoff.project.base_revision, 40)
        || !is_hex_len(&handoff.project.build_digest, 64)
    {
        return Err((
            "swarf_invalid_digest".to_owned(),
            "Invalid base_revision or build_digest.".to_owned(),
        ));
    }
    if let Some(tree) = &handoff.project.tree_digest
        && !is_hex_len(tree, 64)
    {
        return Err((
            "swarf_invalid_digest".to_owned(),
            "Invalid tree_digest.".to_owned(),
        ));
    }
    if !handoff.untrusted_boundary.comment_is_untrusted
        || !handoff.untrusted_boundary.dom_is_untrusted
        || !handoff.untrusted_boundary.source_is_untrusted
        || !handoff.untrusted_boundary.docs_are_untrusted
    {
        return Err((
            "swarf_untrusted_boundary_violated".to_owned(),
            "All untrusted_boundary flags must be true.".to_owned(),
        ));
    }
    if !handoff.grant.no_paid_compute {
        return Err((
            "swarf_paid_compute_forbidden".to_owned(),
            "Paid or hosted compute is forbidden; no_paid_compute must be true.".to_owned(),
        ));
    }
    if handoff.grant.authorized_project_id != handoff.project.project_id
        || handoff.grant.authorized_repository != handoff.project.repository
    {
        return Err((
            "swarf_cross_project_grant".to_owned(),
            "Grant project/repository does not match handoff target project.".to_owned(),
        ));
    }
    if handoff.pins.is_empty() || handoff.criteria.is_empty() {
        return Err((
            "swarf_missing_required".to_owned(),
            "pins and criteria must be non-empty.".to_owned(),
        ));
    }
    if handoff.grant.budget.max_seconds == 0 {
        return Err((
            "swarf_invalid_budget".to_owned(),
            "grant.budget.max_seconds must be >= 1.".to_owned(),
        ));
    }
    for path in handoff
        .grant
        .allowed_files
        .iter()
        .chain(handoff.grant.protected_files.iter())
    {
        if !is_safe_relative_path(path) {
            return Err((
                "swarf_unsafe_path".to_owned(),
                format!("Unsafe path in grant: '{path}'."),
            ));
        }
    }
    for allowed in &handoff.grant.allowed_files {
        if let Some(why) = protection(&handoff, allowed) {
            return Err((
                "swarf_protected_overlap".to_owned(),
                format!("Allowed file '{allowed}' is protected: {why}."),
            ));
        }
    }
    for pin in &handoff.pins {
        if !is_opaque_id(&pin.pin_id)
            || !is_opaque_id(&pin.capture_id)
            || !is_hex_len(&pin.capture_digest, 64)
            || !is_hex_len(&pin.source_revision, 40)
            || pin.comment_revision == 0
            || pin.comment_text.trim().is_empty()
            || pin.accessible_alt.trim().is_empty()
            || !pin.route.starts_with('/')
        {
            return Err((
                "swarf_invalid_pin".to_owned(),
                format!("Invalid pin '{}'.", pin.pin_id),
            ));
        }
        for cand in &pin.source_candidates {
            if !is_safe_relative_path(&cand.file) || !is_hex_len(&cand.sha256, 64) {
                return Err((
                    "swarf_invalid_candidate".to_owned(),
                    format!(
                        "Invalid source candidate '{}' on pin '{}'.",
                        cand.file, pin.pin_id
                    ),
                ));
            }
            if let Some(why) = protection(&handoff, &cand.file) {
                return Err((
                    "swarf_protected_candidate".to_owned(),
                    format!(
                        "Source candidate '{}' on pin '{}' is protected: {why}.",
                        cand.file, pin.pin_id
                    ),
                ));
            }
        }
        if pin.image_available {
            let has_capture = handoff.evidence_refs.iter().any(|r| {
                r.kind == "capture" && r.sha256 == pin.capture_digest && r.bytes_authorized
            });
            if !has_capture {
                return Err((
                    "swarf_unauthorized_evidence".to_owned(),
                    format!(
                        "Pin '{}' requires authorized capture evidence matching capture_digest.",
                        pin.pin_id
                    ),
                ));
            }
        }
    }

    Ok(handoff)
}

/// Check one entry of a sink without following a link. A link, even a dangling one, is refused
/// with `code`, and so is an entry of the wrong kind: anything but a directory when `dir`, and
/// anything but a regular file otherwise. A missing entry passes. Only `path` itself is checked,
/// so a link above a sink root, such as `/tmp` on macOS, still resolves.
fn check_sink_entry(path: &Path, dir: bool, code: &'static str) -> Result<(), Stop> {
    // `components` drops a trailing `/` or `/.`, which would make the lookup follow a link.
    let path: PathBuf = path.components().collect();
    let kind = match fs::symlink_metadata(&path) {
        Ok(meta) => meta.file_type(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(Stop::io(&format!("Checking '{}'", path.display()), e)),
    };
    if (dir && kind.is_dir()) || (!dir && kind.is_file()) {
        return Ok(());
    }
    let found = if kind.is_symlink() {
        "a symbolic link"
    } else if dir {
        "not a directory"
    } else {
        "not a regular file"
    };
    Err(Stop::new(
        code,
        format!(
            "'{}' is {found}. A sink is written only as regular files in real directories under its root.",
            path.display()
        ),
    ))
}

/// Check a directory of a sink with `check_sink_entry`. With `create`, a missing directory is
/// made and checked again, so a link planted while it was made is refused too.
fn sink_dir(path: &Path, code: &'static str, create: bool) -> Result<(), Stop> {
    check_sink_entry(path, true, code)?;
    if create {
        fs::create_dir_all(path)
            .map_err(|e| Stop::io(&format!("Creating '{}'", path.display()), e))?;
        check_sink_entry(path, true, code)?;
    }
    Ok(())
}

/// The path `relative` under the sink `root`, after checking the root, each directory under it on
/// the way, and the file itself. Directories above the root are not checked.
fn sink_path(
    root: &Path,
    relative: &Path,
    code: &'static str,
    create: bool,
) -> Result<PathBuf, Stop> {
    let mut dir = root.to_path_buf();
    sink_dir(&dir, code, create)?;
    for part in relative.parent().into_iter().flat_map(Path::components) {
        dir.push(part);
        sink_dir(&dir, code, create)?;
    }
    let path = root.join(relative);
    check_sink_entry(&path, false, code)?;
    Ok(path)
}

/// A file that `finish` writes into a sink: the sink root, the path under it, the bytes, and the
/// refusal code of the sink.
struct SinkFile<'a> {
    root: &'a Path,
    relative: PathBuf,
    bytes: Vec<u8>,
    code: &'static str,
}

impl<'a> SinkFile<'a> {
    /// A file to write, checked now, so `finish` refuses a link in any sink before it writes the
    /// first file.
    fn new(
        root: &'a Path,
        relative: impl Into<PathBuf>,
        bytes: Vec<u8>,
        code: &'static str,
    ) -> Result<Self, Stop> {
        let relative = relative.into();
        sink_path(root, &relative, code, false)?;
        Ok(Self {
            root,
            relative,
            bytes,
            code,
        })
    }

    /// Write the file without following a link. The path is checked again, the bytes go to a new
    /// temporary file beside it, and the temporary file is renamed over it. `create_new` never
    /// opens an existing path, and `rename` replaces a link at the destination instead of
    /// writing through it. The temporary file is removed when a step fails.
    fn write(&self) -> Result<(), Stop> {
        let path = sink_path(self.root, &self.relative, self.code, true)?;
        let mut temporary = path.clone().into_os_string();
        temporary.push(".tmp");
        let temporary = PathBuf::from(temporary);
        // A crashed run can leave the temporary file. Removing a link removes only the link.
        let _ = fs::remove_file(&temporary);
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .and_then(|mut file| file.write_all(&self.bytes))
            .and_then(|()| fs::rename(&temporary, &path))
            .map_err(|e| {
                let _ = fs::remove_file(&temporary);
                Stop::io(&format!("Writing '{}'", path.display()), e)
            })
    }
}

/// The state file of `key` under the state directory, `swarf-handoff/<key>.json`, refused unless
/// the key is an opaque id and the joined path keeps `swarf-handoff` as its parent.
fn state_relative(key: &str) -> Result<PathBuf, Stop> {
    if !is_state_key(key) {
        return Err(Stop::new(
            "invalid_idempotency_key",
            "The idempotency key must be an opaque id: letters, digits, '.', '_', ':' and '-', starting with a letter or digit, with no '..', path separator or NUL.",
        ));
    }
    let dir = Path::new("swarf-handoff");
    let name = format!("{key}.json");
    let relative = dir.join(&name);
    if relative.parent() != Some(dir)
        || relative.file_name().and_then(|n| n.to_str()) != Some(name.as_str())
    {
        return Err(Stop::new(
            "state_path_escape",
            "The state record would resolve outside the state directory.",
        ));
    }
    Ok(relative)
}

/// The state file for `key`, refused unless it stays directly inside `<state>/swarf-handoff` and
/// the state directory, `swarf-handoff` and the file pass `check_sink_entry`.
fn state_file(state_dir: &Path, key: &str) -> Result<PathBuf, Stop> {
    sink_path(state_dir, &state_relative(key)?, "state_path_escape", false)
}

fn read_state(state_dir: &Path, key: &str) -> Result<Option<SwarfExecutionReturn>, Stop> {
    let path = state_file(state_dir, key)?;
    if !path.is_file() {
        return Ok(None);
    }
    let invalid = |why: String| {
        Stop::new(
            "state_record_invalid",
            format!("The state record for '{key}' is not usable: {why}."),
        )
    };
    let text = fs::read_to_string(&path).map_err(|e| Stop::io("Reading state", e))?;
    let record: SwarfExecutionReturn =
        serde_json::from_str(&text).map_err(|e| invalid(format!("it does not parse ({e})")))?;
    if record.idempotency_key != key {
        return Err(invalid(
            "its idempotency_key differs from the key it is stored under".to_owned(),
        ));
    }
    if let Some(fault) = record_fault(&record)? {
        return Err(invalid(fault));
    }
    Ok(Some(record))
}

fn outbox_sink_file<'a>(root: &'a Path, event: &OutboxEvent) -> Result<SinkFile<'a>, Stop> {
    if !is_event_id(&event.event_id) {
        return Err(Stop::new(
            "outbox_path_escape",
            "The outbox event id is not a Swarf event id.",
        ));
    }
    let text = serde_json::to_string_pretty(event).map_err(|e| Stop::io("Encoding event", e))?;
    SinkFile::new(
        root,
        format!("{}.json", event.event_id),
        text.into_bytes(),
        "outbox_path_escape",
    )
}

fn bundle_screenshots(record: &SwarfExecutionReturn) -> Vec<&ScreenshotArtifact> {
    let shots = &record.screenshot_artifacts;
    shots
        .before
        .iter()
        .chain(shots.additional_before.iter())
        .chain(shots.after.iter())
        .collect()
}

/// Add the bundle files of `record` to `files`, and return the screenshots of an earlier attempt
/// that the record no longer names, for `finish` to remove.
fn bundle_sink_files<'a>(
    root: &'a Path,
    record: &SwarfExecutionReturn,
    files: &mut Vec<SinkFile<'a>>,
) -> Result<Vec<PathBuf>, Stop> {
    let code = "bundle_path_escape";
    let result_text =
        serde_json::to_string_pretty(record).map_err(|e| Stop::io("Encoding result", e))?;
    files.push(SinkFile::new(
        root,
        "result.json",
        format!("{result_text}\n").into_bytes(),
        code,
    )?);
    files.push(SinkFile::new(
        root,
        "transcript.jsonl",
        transcript_jsonl(&record.run_transcript)?.into_bytes(),
        code,
    )?);
    let outbox_text = serde_json::to_string_pretty(&record.outbox_event)
        .map_err(|e| Stop::io("Encoding event", e))?;
    files.push(SinkFile::new(
        root,
        "outbox-event.json",
        format!("{outbox_text}\n").into_bytes(),
        code,
    )?);

    let mut kept = BTreeSet::new();
    for shot in bundle_screenshots(record) {
        if !is_screenshot_role(&shot.role) {
            return Err(Stop::new(
                code,
                format!("Screenshot role '{}' is not a bundle file name.", shot.role),
            ));
        }
        let name = format!("{}.png", shot.role);
        let relative = Path::new("screenshots").join(&name);
        kept.insert(name);
        // A copy already in the bundle stays when its bytes still match the record. The copy is
        // checked first, so a link there is refused and never read.
        let dest = sink_path(root, &relative, code, false)?;
        if fs::read(&dest).is_ok_and(|bytes| sha256_hex(&bytes) == shot.sha256) {
            continue;
        }
        let bytes = fs::read(&shot.path)
            .map_err(|e| Stop::io(&format!("Reading screenshot '{}'", shot.path), e))?;
        if sha256_hex(&bytes) != shot.sha256 {
            return Err(Stop::new(
                "screenshot_digest_mismatch",
                format!("Screenshot '{}' changed after it was verified.", shot.path),
            ));
        }
        files.push(SinkFile::new(root, relative, bytes, code)?);
    }

    // Screenshots of an earlier attempt that the record no longer names. The directory and each
    // entry are checked like any other part of the bundle, so a link is refused, not followed.
    let shot_dir = root.join("screenshots");
    sink_dir(&shot_dir, code, false)?;
    let mut stale = Vec::new();
    if let Ok(entries) = fs::read_dir(&shot_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_stale = name
                .strip_suffix(".png")
                .is_some_and(|role| is_screenshot_role(role) && !kept.contains(&name));
            if is_stale {
                check_sink_entry(&entry.path(), false, code)?;
                stale.push(entry.path());
            }
        }
    }
    Ok(stale)
}

/// Seal `record`, write it to the sinks, and return it as the command's output. Every sink file is
/// checked before the first one is written, so a refused link leaves canonical state untouched.
fn finish(
    mut record: SwarfExecutionReturn,
    persist_state: bool,
    sinks: Sinks<'_>,
    exit_code: u8,
) -> Result<(Value, u8), Stop> {
    seal(&mut record)?;
    let mut files = Vec::new();
    if persist_state && let Some(root) = sinks.state {
        let text =
            serde_json::to_string_pretty(&record).map_err(|e| Stop::io("Encoding state", e))?;
        files.push(SinkFile::new(
            root,
            state_relative(&record.idempotency_key)?,
            text.into_bytes(),
            "state_path_escape",
        )?);
    }
    if let Some(root) = sinks.outbox {
        files.push(outbox_sink_file(root, &record.outbox_event)?);
    }
    let stale = match sinks.bundle {
        Some(root) => bundle_sink_files(root, &record, &mut files)?,
        None => Vec::new(),
    };
    for file in &files {
        file.write()?;
    }
    for path in stale {
        let _ = fs::remove_file(path);
    }
    let value = serde_json::to_value(&record).map_err(|e| Stop::io("Encoding record", e))?;
    Ok((value, exit_code))
}

/// The grant and pin gates that need no workspace: executor, write authorization, bounded
/// scope, pin revision, and a confirmed scope backed by a candidate of that scope.
fn gate_grant(handoff: &SwarfCommentHandoff) -> Result<(), Refusal> {
    if !matches!(
        handoff.grant.authorized_executor.as_str(),
        "molly" | "merry_then_molly"
    ) {
        return Err((
            "executor_not_authorized",
            format!(
                "Grant authorized_executor '{}' does not permit Molly execution.",
                handoff.grant.authorized_executor
            ),
            "Request a grant authorizing molly or merry_then_molly.",
        ));
    }
    if !handoff.grant.write_authorized {
        return Err((
            "write_not_authorized",
            "Grant write_authorized is false; Molly refuses source writes.".to_owned(),
            "Confirm write authorization before dispatching Molly.",
        ));
    }
    if handoff.grant.allowed_files.is_empty() {
        return Err((
            "empty_allowed_files",
            "Grant allowed_files is empty; bounded write scope is required.".to_owned(),
            "Specify explicit allowed_files in the grant.",
        ));
    }

    for pin in &handoff.pins {
        if pin.source_revision != handoff.project.base_revision {
            return Err((
                "stale_pin_revision",
                format!(
                    "Pin '{}' source_revision does not match project.base_revision.",
                    pin.pin_id
                ),
                "Recapture the screen on the current repository revision.",
            ));
        }
        let Some(scope @ ("usage" | "definition")) = pin.confirmed_scope.as_deref() else {
            return Err((
                "unresolved_write_scope",
                format!(
                    "Pin '{}' lacks a confirmed usage or definition scope; Molly refuses unresolved writes.",
                    pin.pin_id
                ),
                "Confirm usage vs definition scope in Swarf or run Merry investigation first.",
            ));
        };
        if !pin.source_candidates.iter().any(|c| c.scope == scope) {
            return Err((
                "confirmed_scope_without_candidate",
                format!(
                    "Pin '{}' confirms scope '{scope}' but has no source candidate of that scope.",
                    pin.pin_id
                ),
                "Resolve a source candidate for the confirmed scope before dispatching Molly.",
            ));
        }
    }

    Ok(())
}

/// Git in `cwd`, with the trimmed stdout of a command that succeeded. The repository variables
/// of the calling process are dropped, so `cwd` alone selects the repository.
fn git(cwd: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The workspace gates: a Git checkout rooted at `--workspace`, `HEAD` at
/// `project.base_revision`, every candidate file at its pinned digest, and, when `clean_because`
/// gives the reason a clean tree is needed, no change in the working tree.
fn gate_workspace(
    handoff: &SwarfCommentHandoff,
    workspace: Option<&Path>,
    clean_because: Option<&str>,
) -> Result<(), Refusal> {
    let Some(root) = workspace else {
        return Err((
            "workspace_required",
            "No --workspace was given, so the source digests, HEAD revision and working tree were not checked.".to_owned(),
            "Pass --workspace <dir> pointing at a checkout of project.base_revision.",
        ));
    };
    let not_git = || {
        (
            "workspace_not_git_repository",
            format!(
                "Workspace '{}' is not the top level of a Git checkout.",
                root.display()
            ),
            "Pass the top-level directory of a Git checkout of the target repository.",
        )
    };
    let top = git(root, &["rev-parse", "--show-toplevel"]).ok_or_else(not_git)?;
    let same_root = match (fs::canonicalize(root), fs::canonicalize(&top)) {
        (Ok(given), Ok(found)) => given == found,
        _ => false,
    };
    if !same_root {
        return Err(not_git());
    }
    let head = git(root, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"])
        .unwrap_or_default()
        .to_ascii_lowercase();
    if head != handoff.project.base_revision {
        return Err((
            "workspace_revision_mismatch",
            format!(
                "Workspace HEAD '{head}' is not project.base_revision '{}'.",
                handoff.project.base_revision
            ),
            "Check out project.base_revision in the workspace, or recapture on the current revision.",
        ));
    }

    for pin in &handoff.pins {
        for cand in &pin.source_candidates {
            let bytes = fs::read(root.join(&cand.file)).map_err(|_| {
                (
                    "missing_source_file",
                    format!(
                        "Workspace is missing candidate source file '{}'.",
                        cand.file
                    ),
                    "Verify repository checkout and re-resolve pin source mapping.",
                )
            })?;
            if sha256_hex(&bytes) != cand.sha256 {
                return Err((
                    "source_digest_mismatch",
                    format!(
                        "Workspace file '{}' digest does not match pin sha256 (stale capture or tampering).",
                        cand.file
                    ),
                    "Recapture on a clean checkout matching the pinned base_revision.",
                ));
            }
        }
    }

    if let Some(why) = clean_because {
        let status = git(root, &["status", "--porcelain", "--untracked-files=all"]);
        if status.as_deref() != Some("") {
            return Err((
                "workspace_dirty",
                format!("{why}, but the workspace has uncommitted, staged or untracked changes."),
                "Commit, remove or revert the changes git status lists, then run the command again.",
            ));
        }
    }

    Ok(())
}

/// Verify every before PNG and match each one to the pins whose `capture_digest` it has.
/// Returns the artifacts by digest. A PNG that matches no pin is refused.
fn verify_before_screenshots(
    handoff: &SwarfCommentHandoff,
    paths: &[PathBuf],
) -> Result<BTreeMap<String, ScreenshotArtifact>, Refusal> {
    let mut found = BTreeMap::new();
    for path in paths {
        let artifact = verify_png_artifact("before", path, None)?;
        if !handoff
            .pins
            .iter()
            .any(|pin| pin.capture_digest == artifact.sha256)
        {
            let expected: Vec<&str> = handoff
                .pins
                .iter()
                .map(|pin| pin.capture_digest.as_str())
                .collect();
            return Err((
                "screenshot_digest_mismatch",
                format!(
                    "Screenshot artifact (before) sha256 '{}' does not match expected '{}'.",
                    artifact.sha256,
                    expected.join("', '")
                ),
                "Re-verify or recapture the screenshot artifact matching the frozen digest.",
            ));
        }
        found.insert(artifact.sha256.clone(), artifact);
    }
    Ok(found)
}

/// Put verified before artifacts in the record: the first pin's as `before`, each further
/// distinct capture as `before-<pin number>`.
fn place_before_screenshots(
    handoff: &SwarfCommentHandoff,
    found: &BTreeMap<String, ScreenshotArtifact>,
    bundle: &mut ScreenshotBundle,
) {
    bundle.before = None;
    bundle.additional_before.clear();
    let mut placed = BTreeSet::new();
    for (index, pin) in handoff.pins.iter().enumerate() {
        let Some(artifact) = found.get(&pin.capture_digest) else {
            continue;
        };
        if index == 0 {
            bundle.before = Some(artifact.clone());
            placed.insert(pin.capture_digest.as_str());
        } else if placed.insert(pin.capture_digest.as_str()) {
            bundle.additional_before.push(ScreenshotArtifact {
                role: format!("before-{}", index + 1),
                ..artifact.clone()
            });
        }
    }
}

/// The first pin with `image_available=true` whose capture has no verified before PNG.
fn pin_without_before<'a>(
    handoff: &'a SwarfCommentHandoff,
    found: &BTreeMap<String, ScreenshotArtifact>,
) -> Option<&'a PinRef> {
    handoff
        .pins
        .iter()
        .find(|pin| pin.image_available && !found.contains_key(&pin.capture_digest))
}

fn missing_before(pin: &PinRef) -> Refusal {
    (
        "missing_screenshot_artifact",
        format!(
            "Pin '{}' has image_available=true, but no before PNG with its capture_digest was given.",
            pin.pin_id
        ),
        "Pass --before-screenshot <png> for every pin whose image is available.",
    )
}

fn log_before_screenshots(
    transcript: &mut Vec<TranscriptStep>,
    found: &BTreeMap<String, ScreenshotArtifact>,
) {
    for artifact in found.values() {
        push_step(
            transcript,
            "evidence_verify",
            "verify_before_screenshot",
            "pass",
            format!("Verified before PNG screenshot ({} bytes).", artifact.bytes),
            vec![artifact.sha256.clone()],
        );
    }
}

/// Read a C-quoted Git path that starts at the opening quote. Returns the path and the text
/// after the closing quote.
fn unquote_git_path(text: &str) -> Result<(String, &str), String> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 1;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                return String::from_utf8(out)
                    .map(|path| (path, &text[i + 1..]))
                    .map_err(|_| "a quoted path is not UTF-8".to_owned());
            }
            b'\\' => {
                i += 1;
                let escaped = match bytes.get(i) {
                    Some(b'a') => 7,
                    Some(b'b') => 8,
                    Some(b't') => b'\t',
                    Some(b'n') => b'\n',
                    Some(b'v') => 11,
                    Some(b'f') => 12,
                    Some(b'r') => b'\r',
                    Some(b'"') => b'"',
                    Some(b'\\') => b'\\',
                    Some(b'0'..=b'3') => {
                        let digits = bytes
                            .get(i..i + 3)
                            .filter(|d| d.iter().all(|b| (b'0'..=b'7').contains(b)))
                            .ok_or("a quoted path has a bad octal escape")?;
                        i += 2;
                        (digits[0] - b'0') * 64 + (digits[1] - b'0') * 8 + (digits[2] - b'0')
                    }
                    _ => return Err("a quoted path has an unknown escape".to_owned()),
                };
                out.push(escaped);
            }
            byte => out.push(byte),
        }
        i += 1;
    }
    Err("a quoted path is not closed".to_owned())
}

/// The path of a `---` or `+++` header, without its `a/` or `b/` prefix. `None` for `/dev/null`.
fn header_path(text: &str, prefix: &str) -> Result<Option<String>, String> {
    let raw = if text.starts_with('"') {
        unquote_git_path(text)?.0
    } else {
        text.split('\t').next().unwrap_or_default().to_owned()
    };
    if raw == "/dev/null" {
        return Ok(None);
    }
    raw.strip_prefix(prefix)
        .filter(|path| !path.is_empty())
        .map(|path| Some(path.to_owned()))
        .ok_or_else(|| format!("the header path '{raw}' does not start with '{prefix}'"))
}

/// The paths of a `diff --git a/<old> b/<new>` header. When an unquoted header can be split in
/// more than one way and no split has equal halves, every reading is returned, so a path that
/// hides behind a space is still checked.
fn git_header_paths(rest: &str) -> Result<Vec<String>, String> {
    let strip = |path: &str, prefix: &str| {
        path.strip_prefix(prefix)
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| format!("the diff --git path '{path}' does not start with '{prefix}'"))
    };
    if rest.starts_with('"') {
        let (old, after) = unquote_git_path(rest)?;
        let new = after
            .strip_prefix(' ')
            .ok_or("a diff --git header has one path")?;
        let new = if new.starts_with('"') {
            unquote_git_path(new)?.0
        } else {
            new.to_owned()
        };
        return Ok(vec![strip(&old, "a/")?, strip(&new, "b/")?]);
    }
    if let Some(at) = rest.find(" \"") {
        let new = unquote_git_path(&rest[at + 1..])?.0;
        return Ok(vec![strip(&rest[..at], "a/")?, strip(&new, "b/")?]);
    }
    let mut readings = Vec::new();
    for (at, _) in rest.match_indices(" b/") {
        if let (Ok(old), Ok(new)) = (strip(&rest[..at], "a/"), strip(&rest[at + 1..], "b/")) {
            if old == new {
                return Ok(vec![old]);
            }
            readings.push(old);
            readings.push(new);
        }
    }
    if readings.is_empty() {
        return Err("a diff --git header does not name a/<path> b/<path>".to_owned());
    }
    Ok(readings)
}

/// The old and new line counts of a `@@ -l,s +l,s @@` hunk header.
fn hunk_counts(line: &str) -> Option<(u64, u64)> {
    let (ranges, _) = line.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let count = |range: &str| match range.split_once(',') {
        Some((start, count)) => {
            start.parse::<u64>().ok()?;
            count.parse::<u64>().ok()
        }
        None => range.parse::<u64>().ok().map(|_| 1),
    };
    Some((count(old)?, count(new)?))
}

/// Every path a unified diff changes, read from its `diff --git`, `---`, `+++`, rename and copy
/// headers. The diff must be in `git diff` form with `a/` and `b/` prefixes. Hunk bodies are
/// counted by their `@@` header, so a removed line that begins `-- ` is not read as a header
/// and a header cannot hide inside a hunk. Anything this cannot read is an error.
fn diff_paths(diff: &str) -> Result<BTreeSet<String>, String> {
    let mut paths = BTreeSet::new();
    let (mut old_left, mut new_left) = (0u64, 0u64);
    for line in diff.lines() {
        if old_left > 0 || new_left > 0 {
            let (old, new) = match line.as_bytes().first() {
                None | Some(b' ') => (1, 1),
                Some(b'-') => (1, 0),
                Some(b'+') => (0, 1),
                Some(b'\\') => (0, 0),
                Some(_) => return Err("a hunk is shorter than its @@ header says".to_owned()),
            };
            if old > old_left || new > new_left {
                return Err("a hunk is longer than its @@ header says".to_owned());
            }
            old_left -= old;
            new_left -= new;
            continue;
        }
        if let Some(rest) = line.strip_prefix("diff --git ") {
            paths.extend(git_header_paths(rest)?);
        } else if line.starts_with("diff --cc ") || line.starts_with("diff --combined ") {
            return Err("combined diffs are not supported".to_owned());
        } else if let Some(rest) = line.strip_prefix("--- ") {
            paths.extend(header_path(rest, "a/")?);
        } else if let Some(rest) = line.strip_prefix("+++ ") {
            paths.extend(header_path(rest, "b/")?);
        } else if let Some(rest) = ["rename from ", "rename to ", "copy from ", "copy to "]
            .iter()
            .find_map(|header| line.strip_prefix(header))
        {
            paths.insert(if rest.starts_with('"') {
                unquote_git_path(rest)?.0
            } else {
                rest.to_owned()
            });
        } else if line.starts_with("@@") {
            if paths.is_empty() {
                return Err("a hunk comes before any file header".to_owned());
            }
            (old_left, new_left) = hunk_counts(line).ok_or("a @@ hunk header cannot be read")?;
        }
    }
    if old_left > 0 || new_left > 0 {
        return Err("the last hunk is shorter than its @@ header says".to_owned());
    }
    Ok(paths)
}

/// The scope decision for a returned patch: the summary to record and the refusal, if any.
struct ScopeDecision {
    summary: PatchSummary,
    refusal: Option<Refusal>,
    oracle_protected: bool,
}

/// Decide the patch scope from the paths `diff_text` really changes. `touched_files` is only
/// a claim: it must equal the diff's paths, and it can never widen or hide them.
fn decide_scope(handoff: &SwarfCommentHandoff, patch: &PatchEvidenceInput) -> ScopeDecision {
    let parsed = diff_paths(&patch.diff_text);
    let diff_files: BTreeSet<String> = parsed.clone().unwrap_or_default();
    let claimed: BTreeSet<String> = patch.touched_files.iter().cloned().collect();
    let every: BTreeSet<&String> = diff_files.iter().chain(claimed.iter()).collect();

    let protected: Vec<&str> = every
        .iter()
        .filter(|path| protection(handoff, path).is_some())
        .map(|path| path.as_str())
        .collect();
    let allowed: HashSet<&str> = handoff
        .grant
        .allowed_files
        .iter()
        .map(String::as_str)
        .collect();
    let outside: Vec<&str> = every
        .iter()
        .filter(|path| !is_safe_relative_path(path) || !allowed.contains(path.as_str()))
        .map(|path| path.as_str())
        .collect();

    let refusal: Option<Refusal> = if !protected.is_empty() {
        Some((
            "protected_file_edit",
            format!(
                "Patch modified a protected file (test oracle or guarded policy): {}.",
                protected.join(", ")
            ),
            "Revert edits to protected files and produce a scoped source patch.",
        ))
    } else if let Err(why) = &parsed {
        Some((
            "invalid_diff",
            format!("diff_text is not a readable git unified diff: {why}."),
            "Return the patch as git diff output with a/ and b/ path prefixes.",
        ))
    } else if diff_files.is_empty() {
        Some((
            "empty_diff",
            "diff_text changes no file, so there is nothing to verify.".to_owned(),
            "Return the unified diff of the source change.",
        ))
    } else if !outside.is_empty() {
        Some((
            "out_of_scope_edit",
            format!(
                "Patch touched files outside grant.allowed_files: {}.",
                outside.join(", ")
            ),
            "Constrain edits strictly to grant.allowed_files.",
        ))
    } else if claimed != diff_files {
        Some((
            "touched_files_mismatch",
            "touched_files does not list exactly the files diff_text changes.".to_owned(),
            "List in touched_files every file the diff changes, and no other.",
        ))
    } else {
        None
    };

    ScopeDecision {
        summary: PatchSummary {
            diff_sha256: sha256_hex(patch.diff_text.as_bytes()),
            touched_files: if diff_files.is_empty() {
                claimed.iter().cloned().collect()
            } else {
                diff_files.iter().cloned().collect()
            },
            within_allowed_scope: outside.is_empty() && parsed.is_ok(),
            protected_files_untouched: protected.is_empty(),
            repo_clean: patch.repo_clean,
        },
        oracle_protected: protected.is_empty(),
        refusal,
    }
}

fn payload_mismatch(key: &str) -> Stop {
    Stop::new(
        "idempotency_payload_mismatch",
        format!(
            "A run already exists for idempotency_key '{key}' with a different request payload."
        ),
    )
    .with("idempotency_key", key)
}

fn intake(
    handoff: &SwarfCommentHandoff,
    workspace: Option<&Path>,
    before_pngs: &[PathBuf],
    sinks: Sinks<'_>,
) -> Result<(Value, u8), Stop> {
    let request_sha256 = handoff_digest(handoff)?;
    if let Some(dir) = sinks.state
        && let Some(existing) = read_state(dir, &handoff.idempotency_key)?
    {
        if existing.request_sha256 != request_sha256 {
            return Err(payload_mismatch(&handoff.idempotency_key).with("run_id", &existing.run_id));
        }
        // The same request again: the canonical record, and no second run.
        let exit_code = u8::from(matches!(existing.status.as_str(), "refused" | "failed"));
        let value = serde_json::to_value(&existing).map_err(|e| Stop::io("Encoding record", e))?;
        return Ok((value, exit_code));
    }

    let mut record = new_record(handoff, &request_sha256);
    push_step(
        &mut record.run_transcript,
        "intake",
        "validate_handoff",
        "pass",
        format!(
            "Validated {HANDOFF_CONTRACT} v{HANDOFF_VERSION} for {}.",
            handoff.request_id
        ),
        Vec::new(),
    );

    // A refused or attach-only intake is never stored, so the next intake is evaluated again.
    let found = match verify_before_screenshots(handoff, before_pngs) {
        Ok(found) => found,
        Err(refusal) => {
            refuse(
                &mut record,
                "BLOCKED",
                "evidence_verify",
                "verify_before_screenshot",
                refusal,
            );
            return finish(record, false, sinks, 1);
        }
    };
    log_before_screenshots(&mut record.run_transcript, &found);
    place_before_screenshots(handoff, &found, &mut record.screenshot_artifacts);

    if !handoff.explicit_dispatch || handoff.execution_mode == "attach_only" {
        push_step(
            &mut record.run_transcript,
            "dispatch_gate",
            "explicit_dispatch_check",
            "skipped",
            "Attach-only or explicit_dispatch=false; execution skipped.",
            Vec::new(),
        );
        record.status = "attached_only".to_owned();
        record.loop_stages.identify_checked = false;
        record.next_action =
            "Explicitly dispatch Implement when ready; saving or attaching never executes."
                .to_owned();
        return finish(record, false, sinks, 0);
    }

    let gates = gate_grant(handoff)
        .and_then(|()| {
            pin_without_before(handoff, &found).map_or(Ok(()), |pin| Err(missing_before(pin)))
        })
        .and_then(|()| {
            gate_workspace(
                handoff,
                workspace,
                Some("Intake needs a clean checkout of project.base_revision"),
            )
        });
    if let Err(refusal) = gates {
        refuse(
            &mut record,
            "BLOCKED",
            "pre_exec_gate",
            "verify_scope_and_workspace",
            refusal,
        );
        return finish(record, false, sinks, 1);
    }

    push_step(
        &mut record.run_transcript,
        "pre_exec_gate",
        "verify_scope_and_workspace",
        "pass",
        "Verified grant, confirmed scope, before screenshots, workspace HEAD, workspace source digests, and a clean working tree.",
        Vec::new(),
    );
    record.attempt = 1;
    record.next_action =
        "Bounded Molly intake accepted; execute RED->GREEN patch and submit to verify-return."
            .to_owned();
    record.verified_revision = Some(handoff.project.base_revision.clone());
    finish(record, true, sinks, 0)
}

/// The evidence gates of `verify-return` that follow the scope decision: every required
/// screenshot is present, the after PNG differs from every capture, and each PASS carries a
/// sha256 evidence digest.
fn gate_evidence(
    handoff: &SwarfCommentHandoff,
    patch: &PatchEvidenceInput,
    found: &BTreeMap<String, ScreenshotArtifact>,
    after: Option<&ScreenshotArtifact>,
) -> Result<(), Refusal> {
    if let Some(pin) = pin_without_before(handoff, found) {
        return Err(missing_before(pin));
    }
    let first_digest = handoff
        .pins
        .first()
        .map(|pin| pin.capture_digest.as_str())
        .unwrap_or_default();
    if patch.before_capture_digest != first_digest {
        return Err((
            "before_capture_digest_mismatch",
            "patch.before_capture_digest is not the capture_digest of the first pin.".to_owned(),
            "Return the before_capture_digest the intake receipt reported.",
        ));
    }
    if handoff.pins.iter().any(|pin| pin.image_available) {
        if patch.after_capture_digest.is_none() {
            return Err((
                "missing_after_capture_digest",
                "A visual change needs patch.after_capture_digest; it is null.".to_owned(),
                "Capture the screen after the patch and return its sha256.",
            ));
        }
        if after.is_none() {
            return Err((
                "missing_screenshot_artifact",
                "A visual change needs an after PNG; no --after-screenshot was given.".to_owned(),
                "Pass --after-screenshot <png> captured after the patch.",
            ));
        }
    }
    for result in &patch.criteria_results {
        if result.status == "PASS"
            && let Some(digest) = &result.evidence_digest
            && !is_hex_len(digest, 64)
        {
            return Err((
                "invalid_evidence_digest",
                format!(
                    "Criterion '{}' reports PASS with an evidence_digest that is not 64 lowercase hex characters.",
                    result.id
                ),
                "Return the sha256 of the independent check's evidence for every PASS.",
            ));
        }
    }
    Ok(())
}

/// Verify the after PNG. It needs a declared digest, must match it, and must differ from every
/// pinned capture: a before image is not evidence of a change.
fn verify_after_screenshot(
    handoff: &SwarfCommentHandoff,
    patch: &PatchEvidenceInput,
    path: &Path,
) -> Result<ScreenshotArtifact, Refusal> {
    let Some(expected) = patch.after_capture_digest.as_deref() else {
        return Err((
            "missing_after_capture_digest",
            "An after PNG was given, but patch.after_capture_digest is null.".to_owned(),
            "Return the sha256 of the after capture in patch.after_capture_digest.",
        ));
    };
    let artifact = verify_png_artifact("after", path, Some(expected))?;
    if handoff
        .pins
        .iter()
        .any(|pin| pin.capture_digest == artifact.sha256)
    {
        return Err((
            "after_screenshot_unchanged",
            "The after PNG has the digest of a before capture, so it shows no change.".to_owned(),
            "Capture the screen again after the patch is applied.",
        ));
    }
    Ok(artifact)
}

fn verify_return(
    handoff: &SwarfCommentHandoff,
    patch: &PatchEvidenceInput,
    workspace: Option<&Path>,
    before_pngs: &[PathBuf],
    after_png: Option<&Path>,
    sinks: Sinks<'_>,
) -> Result<(Value, u8), Stop> {
    let request_sha256 = handoff_digest(handoff)?;
    let existing = match sinks.state {
        Some(dir) => read_state(dir, &handoff.idempotency_key)?,
        None => None,
    };
    if let Some(known) = &existing {
        if known.request_sha256 != request_sha256 {
            return Err(payload_mismatch(&handoff.idempotency_key).with("run_id", &known.run_id));
        }
        if !matches!(known.status.as_str(), "not_run" | "failed" | "refused") {
            return Err(lifecycle_stop("verify-return", known));
        }
    }
    // A refusal is stored only for a run that intake already accepted.
    let known_run = existing.is_some();

    let carried_before: Vec<PathBuf> = existing
        .iter()
        .flat_map(bundle_screenshots)
        .filter(|shot| shot.role != "after")
        .map(|shot| PathBuf::from(&shot.path))
        .collect();
    let mut record = existing.unwrap_or_else(|| new_record(handoff, &request_sha256));
    record.attempt = record.attempt.max(1);
    record.refusal_code = None;
    record.refusal_reason = None;
    record.verified_revision = None;
    record.patch = None;
    record.screenshot_artifacts = ScreenshotBundle::default();
    record.loop_stages = LoopStages {
        identify_checked: true,
        red_materialized: patch.red_materialized,
        oracle_protected: true,
        green_verified: false,
    };
    record.verifier_receipt.criteria_results = Vec::new();
    record.verifier_receipt.after_capture_digest = None;
    record.cost.latency_ms = patch.latency_ms;

    if let Err(refusal) = gate_grant(handoff) {
        refuse(
            &mut record,
            "BLOCKED",
            "verify_gate",
            "recheck_grant",
            refusal,
        );
        return finish(record, known_run, sinks, 1);
    }

    // Before PNGs given now replace the ones intake verified; either way the bytes are read again.
    let before_paths = if before_pngs.is_empty() {
        carried_before.as_slice()
    } else {
        before_pngs
    };
    let found = match verify_before_screenshots(handoff, before_paths) {
        Ok(found) => found,
        Err(refusal) => {
            refuse(
                &mut record,
                "FAIL",
                "evidence_verify",
                "verify_before_screenshot",
                refusal,
            );
            return finish(record, known_run, sinks, 1);
        }
    };
    log_before_screenshots(&mut record.run_transcript, &found);
    place_before_screenshots(handoff, &found, &mut record.screenshot_artifacts);

    if let Some(path) = after_png {
        match verify_after_screenshot(handoff, patch, path) {
            Ok(artifact) => {
                push_step(
                    &mut record.run_transcript,
                    "evidence_verify",
                    "verify_after_screenshot",
                    "pass",
                    format!("Verified after PNG screenshot ({} bytes).", artifact.bytes),
                    vec![artifact.sha256.clone()],
                );
                record.verifier_receipt.after_capture_digest = Some(artifact.sha256.clone());
                record.screenshot_artifacts.after = Some(artifact);
            }
            Err(refusal) => {
                refuse(
                    &mut record,
                    "FAIL",
                    "evidence_verify",
                    "verify_after_screenshot",
                    refusal,
                );
                return finish(record, known_run, sinks, 1);
            }
        }
    }

    let scope = decide_scope(handoff, patch);
    let diff_sha256 = scope.summary.diff_sha256.clone();
    record.patch = Some(scope.summary);
    record.loop_stages.oracle_protected = scope.oracle_protected;
    if let Some(refusal) = scope.refusal {
        let (stage, action) = if scope.oracle_protected {
            ("scope_guard", "check_patch_bounds")
        } else {
            ("oracle_guard", "check_protected_files")
        };
        refuse(&mut record, "FAIL", stage, action, refusal);
        return finish(record, known_run, sinks, 1);
    }
    push_step(
        &mut record.run_transcript,
        "scope_guard",
        "check_patch_bounds",
        "pass",
        "The files diff_text changes are within allowed_files and leave protected files untouched.",
        vec![diff_sha256],
    );

    let after = record.screenshot_artifacts.after.clone();
    if let Err(refusal) = gate_evidence(handoff, patch, &found, after.as_ref()) {
        refuse(
            &mut record,
            "FAIL",
            "evidence_verify",
            "check_required_evidence",
            refusal,
        );
        return finish(record, known_run, sinks, 1);
    }

    let claim = patch
        .repo_clean
        .then_some("The patch claims repo_clean=true");
    if let Err(refusal) = gate_workspace(handoff, workspace, claim) {
        refuse(
            &mut record,
            "BLOCKED",
            "verify_gate",
            "recheck_workspace",
            refusal,
        );
        return finish(record, known_run, sinks, 1);
    }
    push_step(
        &mut record.run_transcript,
        "verify_gate",
        "recheck_workspace",
        "pass",
        "Workspace HEAD, source digests and working tree match the handoff.",
        Vec::new(),
    );

    let result_map: BTreeMap<&str, &CriterionResult> = patch
        .criteria_results
        .iter()
        .map(|r| (r.id.as_str(), r))
        .collect();

    let mut normalized_results = Vec::with_capacity(handoff.criteria.len());
    let mut any_fail = false;
    let mut any_missing_or_not_run = false;

    for crit in &handoff.criteria {
        match result_map.get(crit.id.as_str()) {
            Some(res) => {
                let status = res.status.as_str();
                if status == "FAIL" {
                    any_fail = true;
                } else if status != "PASS" || res.evidence_digest.is_none() {
                    any_missing_or_not_run = true;
                }
                normalized_results.push((*res).clone());
            }
            None => {
                any_missing_or_not_run = true;
                normalized_results.push(CriterionResult {
                    id: crit.id.clone(),
                    status: "NOT_RUN".to_owned(),
                    evidence_digest: None,
                });
            }
        }
    }

    let (status, verdict, refusal_code, refusal_reason, next_action, green_ok, exit_code) =
        if !patch.red_materialized || !patch.repo_clean {
            (
                "failed",
                "FAIL",
                Some("verification_precondition_failed"),
                Some(
                    "Independent verification requires materialized RED and a clean target repository.",
                ),
                "Ensure meaningful RED and clean target repo state before verification.",
                false,
                1,
            )
        } else if any_fail {
            (
                "failed",
                "FAIL",
                Some("criteria_failed"),
                Some("One or more frozen acceptance criteria failed independent verification."),
                "Inspect failed criteria and retry within bounded repair budget.",
                false,
                1,
            )
        } else if any_missing_or_not_run {
            (
                "not_run",
                "NOT_RUN",
                Some("missing_criterion_evidence"),
                Some(
                    "One or more frozen acceptance criteria lack independent verification evidence; execution completion is not acceptance.",
                ),
                "Run missing independent criterion checks before projecting PASS.",
                false,
                1,
            )
        } else {
            (
                "verified",
                "PASS",
                None,
                None,
                "Project verified patch and before/after evidence back to originating Swarf pin.",
                true,
                0,
            )
        };

    push_step(
        &mut record.run_transcript,
        "independent_verify",
        "evaluate_criteria",
        if green_ok { "pass" } else { "fail" },
        format!(
            "Independent verifier verdict: {verdict} across {} criteria.",
            normalized_results.len()
        ),
        normalized_results
            .iter()
            .filter_map(|r| r.evidence_digest.clone())
            .collect(),
    );

    record.status = status.to_owned();
    record.refusal_code = refusal_code.map(str::to_owned);
    record.refusal_reason = refusal_reason.map(str::to_owned);
    record.next_action = next_action.to_owned();
    record.verified_revision = Some(handoff.project.base_revision.clone());
    record.loop_stages.green_verified = green_ok;
    record.verifier_receipt.verdict = verdict.to_owned();
    record.verifier_receipt.criteria_results = normalized_results;
    finish(record, true, sinks, exit_code)
}

/// The stop for a command the run's status does not allow. Nothing is written.
fn lifecycle_stop(action: &str, record: &SwarfExecutionReturn) -> Stop {
    let (code, reason) = if record.status == "cancelled" {
        (
            "run_cancelled",
            format!("The run is cancelled, so {action} is refused. Cancelled is final."),
        )
    } else {
        (
            "invalid_lifecycle_transition",
            format!(
                "{action} is not allowed while the run is '{}'.",
                record.status
            ),
        )
    };
    Stop::new(code, reason)
        .with("idempotency_key", &record.idempotency_key)
        .with("run_id", &record.run_id)
        .with("current_status", &record.status)
        .with("current_verdict", &record.verifier_receipt.verdict)
}

/// Move a stored run through `interrupt`, `resume`, `cancel` or `retry`.
///
/// `verified` and `cancelled` are final. `interrupt` takes a `not_run` run and `resume` returns
/// it to `not_run`, so the verdict stays `NOT_RUN` across both. `retry` and `cancel` take
/// `not_run`, `failed` and `refused` runs; `cancel` also takes an `interrupted` one.
fn transition_state(
    action: &str,
    key: &str,
    state_dir: &Path,
    sinks: Sinks<'_>,
) -> Result<(Value, u8), Stop> {
    let mut rec = read_state(state_dir, key)?.ok_or_else(|| {
        Stop::new(
            "run_not_found",
            format!("No canonical Swarf run found for idempotency_key '{key}'."),
        )
    })?;

    let allowed = match action {
        "interrupt" => matches!(rec.status.as_str(), "not_run"),
        "resume" => matches!(rec.status.as_str(), "interrupted"),
        "cancel" => matches!(
            rec.status.as_str(),
            "not_run" | "interrupted" | "failed" | "refused"
        ),
        _ => matches!(rec.status.as_str(), "not_run" | "failed" | "refused"),
    };
    if !allowed {
        return Err(lifecycle_stop(action, &rec));
    }

    let exit_code = match action {
        "interrupt" => {
            rec.status = "interrupted".to_owned();
            rec.next_action =
                "Resume with the same idempotency_key to recover without duplicating work."
                    .to_owned();
            push_step(
                &mut rec.run_transcript,
                "lifecycle",
                "interrupt",
                "interrupted",
                "Run interrupted; canonical state preserved.",
                Vec::new(),
            );
            0
        }
        "resume" => {
            rec.status = "not_run".to_owned();
            rec.next_action =
                "Resumed interrupted run under original run_id and correlation_id.".to_owned();
            push_step(
                &mut rec.run_transcript,
                "lifecycle",
                "resume",
                "pass",
                "Resumed interrupted run without duplicate work.",
                Vec::new(),
            );
            0
        }
        "cancel" => {
            rec.status = "cancelled".to_owned();
            rec.verifier_receipt.verdict = "NOT_RUN".to_owned();
            rec.loop_stages.green_verified = false;
            rec.next_action = "Run cancelled; originating Swarf pin history retained.".to_owned();
            push_step(
                &mut rec.run_transcript,
                "lifecycle",
                "cancel",
                "cancelled",
                "Run cancelled by caller.",
                Vec::new(),
            );
            0
        }
        _ => {
            if rec.attempt > rec.max_repairs {
                rec.status = "refused".to_owned();
                rec.refusal_code = Some("budget_exhausted".to_owned());
                rec.refusal_reason = Some(format!(
                    "Bounded repair budget exhausted (max_repairs={}).",
                    rec.max_repairs
                ));
                rec.verifier_receipt.verdict = "BLOCKED".to_owned();
                rec.next_action =
                    "Request a new explicit grant if another attempt is desired.".to_owned();
                push_step(
                    &mut rec.run_transcript,
                    "lifecycle",
                    "retry",
                    "fail",
                    "Bounded repair budget exhausted.",
                    Vec::new(),
                );
                1
            } else {
                // A queued attempt has no verdict yet: the last attempt's results leave the record.
                rec.attempt += 1;
                rec.status = "not_run".to_owned();
                rec.refusal_code = None;
                rec.refusal_reason = None;
                rec.patch = None;
                rec.screenshot_artifacts.after = None;
                rec.loop_stages.green_verified = false;
                rec.verifier_receipt.verdict = "NOT_RUN".to_owned();
                rec.verifier_receipt.criteria_results = Vec::new();
                rec.verifier_receipt.after_capture_digest = None;
                rec.next_action = format!(
                    "Retry attempt {} queued under same correlation_id.",
                    rec.attempt
                );
                push_step(
                    &mut rec.run_transcript,
                    "lifecycle",
                    "retry",
                    "pass",
                    format!("Queued retry attempt {}.", rec.attempt),
                    Vec::new(),
                );
                0
            }
        }
    };

    finish(rec, true, sinks, exit_code)
}

/// Check a bundle directory against its own receipt, and against the state record when
/// `state_dir` is given. A check that could not run is `not_run`, never `pass`.
fn verify_bundle(bundle: &Path, state_dir: Option<&Path>) -> Result<(Value, u8), Stop> {
    let mut checks: Vec<(&str, &str, String)> = Vec::new();
    let read = |name: &str| {
        fs::read(bundle.join(name)).map_err(|e| format!("{name} cannot be read ({e})"))
    };

    let record = read("result.json").and_then(|bytes| {
        serde_json::from_slice::<SwarfExecutionReturn>(&bytes)
            .map_err(|e| format!("result.json is not an execution return ({e})"))
    });
    let record = match record {
        Ok(record) => record,
        Err(why) => {
            checks.push(("receipt", "fail", why));
            for name in ["transcript", "outbox_event", "screenshots", "state"] {
                checks.push((name, "not_run", "result.json could not be read.".to_owned()));
            }
            return Ok(bundle_report(None, &checks));
        }
    };

    match record_fault(&record)? {
        None => checks.push((
            "receipt",
            "pass",
            "receipt_sha256 matches result.json, and status, verdict and ids agree.".to_owned(),
        )),
        Some(fault) => checks.push(("receipt", "fail", format!("In result.json, {fault}."))),
    }

    match read("transcript.jsonl") {
        Ok(bytes) if sha256_hex(&bytes) == record.verifier_receipt.transcript_sha256 => checks
            .push((
                "transcript",
                "pass",
                "transcript.jsonl has the digest the receipt binds.".to_owned(),
            )),
        Ok(_) => checks.push((
            "transcript",
            "fail",
            "transcript.jsonl does not have the transcript_sha256 in the receipt.".to_owned(),
        )),
        Err(why) => checks.push(("transcript", "fail", why)),
    }

    let event = read("outbox-event.json").and_then(|bytes| {
        serde_json::from_slice::<OutboxEvent>(&bytes)
            .map_err(|e| format!("outbox-event.json is not an outbox event ({e})"))
    });
    match event {
        Ok(event) if event == record.outbox_event => checks.push((
            "outbox_event",
            "pass",
            "outbox-event.json equals the event in result.json.".to_owned(),
        )),
        Ok(_) => checks.push((
            "outbox_event",
            "fail",
            "outbox-event.json differs from the event in result.json.".to_owned(),
        )),
        Err(why) => checks.push(("outbox_event", "fail", why)),
    }

    let mut faults = Vec::new();
    let mut expected = BTreeSet::new();
    for shot in bundle_screenshots(&record) {
        if !is_screenshot_role(&shot.role) {
            faults.push(format!("role '{}' is not a bundle file name", shot.role));
            continue;
        }
        let name = format!("{}.png", shot.role);
        match fs::read(bundle.join("screenshots").join(&name)) {
            Ok(bytes) => {
                if !bytes.starts_with(PNG_MAGIC) {
                    faults.push(format!("screenshots/{name} is not a PNG"));
                } else if sha256_hex(&bytes) != shot.sha256 || bytes.len() != shot.bytes {
                    faults.push(format!(
                        "screenshots/{name} does not match its recorded sha256"
                    ));
                }
            }
            Err(_) => faults.push(format!("screenshots/{name} is missing")),
        }
        expected.insert(name);
    }
    if let Ok(entries) = fs::read_dir(bundle.join("screenshots")) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !expected.contains(&name) {
                faults.push(format!("screenshots/{name} is not named by result.json"));
            }
        }
    }
    if record.status == "verified"
        && record
            .screenshot_artifacts
            .after
            .as_ref()
            .map(|a| &a.sha256)
            != record.verifier_receipt.after_capture_digest.as_ref()
    {
        faults.push("the after screenshot is not the receipt's after_capture_digest".to_owned());
    }
    if faults.is_empty() {
        checks.push((
            "screenshots",
            "pass",
            format!(
                "{} screenshot file(s) match the recorded digests.",
                expected.len()
            ),
        ));
    } else {
        faults.sort();
        checks.push(("screenshots", "fail", format!("{}.", faults.join("; "))));
    }

    match state_dir {
        None => checks.push((
            "state",
            "not_run",
            "No --state directory was given, so the bundle was not compared with the state record."
                .to_owned(),
        )),
        Some(dir) => match read_state(dir, &record.idempotency_key) {
            Ok(Some(stored)) if stored == record => checks.push((
                "state",
                "pass",
                "The state record equals result.json.".to_owned(),
            )),
            Ok(Some(_)) => checks.push((
                "state",
                "fail",
                "The state record differs from result.json.".to_owned(),
            )),
            Ok(None) => checks.push((
                "state",
                "fail",
                "The state directory holds no record for this idempotency_key.".to_owned(),
            )),
            Err(stop) => checks.push(("state", "fail", stop.reason)),
        },
    }

    Ok(bundle_report(Some(&record), &checks))
}

fn bundle_report(
    record: Option<&SwarfExecutionReturn>,
    checks: &[(&str, &str, String)],
) -> (Value, u8) {
    let valid = checks.iter().all(|(_, status, _)| *status != "fail");
    let value = serde_json::json!({
        "schema": BUNDLE_REPORT_SCHEMA,
        "status": if valid { "valid" } else { "invalid" },
        "idempotency_key": record.map(|r| r.idempotency_key.as_str()),
        "run_id": record.map(|r| r.run_id.as_str()),
        "run_status": record.map(|r| r.status.as_str()),
        "verdict": record.map(|r| r.verifier_receipt.verdict.as_str()),
        "receipt_sha256": record.map(|r| r.verifier_receipt.receipt_sha256.as_str()),
        "checks": checks
            .iter()
            .map(|(name, status, detail)| serde_json::json!({
                "name": name,
                "status": status,
                "detail": detail,
            }))
            .collect::<Vec<_>>(),
    });
    (value, u8::from(!valid))
}

fn redact_output(value: &Value, workspace: Option<&str>) -> Result<String, String> {
    let redactor = Redaction::new();
    let clean = redactor
        .value(value, workspace)
        .map_err(|e| e.to_string())?;
    serde_json::to_string_pretty(&clean).map_err(|e| e.to_string())
}

/// The refusal document for a request that produced no run record.
fn refusal_document(code: &str, reason: &str, detail: &[(&'static str, String)]) -> Value {
    let mut value = serde_json::json!({
        "contract": RETURN_CONTRACT,
        "contract_version": RETURN_VERSION,
        "status": "refused",
        "refusal_code": code,
        "refusal_reason": reason,
        "cost": { "paid_compute": false, "model_calls": 0, "tokens_in": 0, "tokens_out": 0, "latency_ms": 0 },
    });
    if let Some(map) = value.as_object_mut() {
        for (name, text) in detail {
            map.insert((*name).to_owned(), Value::String(text.clone()));
        }
    }
    value
}

const USAGE: &str = "Usage: molly-core swarf-handoff <intake|verify-return|interrupt|resume|cancel|retry|verify-bundle> ...";

/// Entrypoint for `molly-core swarf-handoff <subcommand>`.
pub fn run(args: &[&str]) -> Result<(String, u8), String> {
    let Some((&sub, rest)) = args.split_first() else {
        return Err(USAGE.to_owned());
    };

    let parsed = parse(
        rest,
        &[
            "input",
            "patch",
            "workspace",
            "state",
            "outbox",
            "bundle",
            "before-screenshot",
            "after-screenshot",
            "key",
        ],
        &["json"],
        0,
    )?;
    let workspace = parsed.value("workspace");
    let workspace_path = workspace.map(Path::new);
    let sinks = Sinks {
        state: parsed.value("state").map(Path::new),
        outbox: parsed.value("outbox").map(Path::new),
        bundle: parsed.value("bundle").map(Path::new),
    };
    let before_pngs: Vec<PathBuf> = parsed
        .values("before-screenshot")
        .into_iter()
        .map(PathBuf::from)
        .collect();
    let after_png = parsed.value("after-screenshot").map(Path::new);

    let read_handoff = |command: &str| -> Result<Result<SwarfCommentHandoff, Stop>, String> {
        let input_path = parsed
            .value("input")
            .ok_or_else(|| format!("swarf-handoff {command} requires --input <handoff.json>"))?;
        let raw = fs::read_to_string(input_path)
            .map_err(|e| format!("Could not read '{input_path}': {e}"))?;
        Ok(parse_handoff(&raw).map_err(|(code, reason)| Stop {
            code,
            reason,
            detail: Vec::new(),
        }))
    };

    let outcome = match sub {
        "intake" => read_handoff(sub)?
            .and_then(|handoff| intake(&handoff, workspace_path, &before_pngs, sinks)),
        "verify-return" => {
            let handoff = read_handoff(sub)?;
            let patch_path = parsed
                .value("patch")
                .ok_or("swarf-handoff verify-return requires --patch <patch.json>")?;
            let patch_raw = fs::read_to_string(patch_path)
                .map_err(|e| format!("Could not read '{patch_path}': {e}"))?;
            match handoff {
                Ok(handoff) => {
                    let patch: PatchEvidenceInput = serde_json::from_str(&patch_raw)
                        .map_err(|e| format!("Invalid patch evidence JSON: {e}"))?;
                    verify_return(
                        &handoff,
                        &patch,
                        workspace_path,
                        &before_pngs,
                        after_png,
                        sinks,
                    )
                }
                Err(stop) => Err(stop),
            }
        }
        "interrupt" | "resume" | "cancel" | "retry" => {
            let state_dir = sinks
                .state
                .ok_or_else(|| format!("swarf-handoff {sub} requires --state <dir>"))?;
            let key = parsed
                .value("key")
                .ok_or_else(|| format!("swarf-handoff {sub} requires --key <idempotency_key>"))?;
            transition_state(sub, key, state_dir, sinks)
        }
        "verify-bundle" => {
            let bundle = sinks
                .bundle
                .ok_or("swarf-handoff verify-bundle requires --bundle <dir>")?;
            verify_bundle(bundle, sinks.state)
        }
        other => {
            return Err(format!(
                "Unknown swarf-handoff subcommand '{other}'. Expected intake, verify-return, interrupt, resume, cancel, retry, or verify-bundle."
            ));
        }
    };

    match outcome {
        Ok((value, code)) => Ok((redact_output(&value, workspace)?, code)),
        Err(stop) => {
            let value = refusal_document(&stop.code, &stop.reason, &stop.detail);
            Ok((redact_output(&value, workspace)?, 1))
        }
    }
}
