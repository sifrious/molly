//! `molly-core swarf-handoff <intake|verify-return|interrupt|resume|cancel|retry>`:
//! Standalone Molly boundary adapter for Swarf comment-to-agent handoffs (MME-5114 / MME-10105 / MME-10107).
//!
//! Consumes the canonical `sifrious.swarf-comment-handoff` v1 DTO without importing any proprietary
//! runtime packages, enforces pre-execution scope/revision/digest/grant/oracle-protection gates,
//! persists canonical idempotent run state, emits full structured run transcripts and verified
//! before/after PNG screenshot artifact bundles, emits neutral `molly.outbox_event.v1` events (MME-9542),
//! and redacts all emitted JSON through `crate::task_journal::redaction::Redaction`.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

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

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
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
) -> Result<ScreenshotArtifact, (&'static str, String, &'static str)> {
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

fn is_hex_len(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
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

struct ReturnBuildArgs<'a> {
    run_id: String,
    attempt: u64,
    status: &'a str,
    refusal_code: Option<&'a str>,
    refusal_reason: Option<String>,
    next_action: &'a str,
    verified_revision: Option<String>,
    loop_stages: LoopStages,
    patch: Option<PatchSummary>,
    screenshot_artifacts: ScreenshotBundle,
    run_transcript: Vec<TranscriptStep>,
    verdict: &'a str,
    criteria_results: Vec<CriterionResult>,
    after_capture_digest: Option<String>,
    latency_ms: u64,
}

fn build_return(handoff: &SwarfCommentHandoff, args: ReturnBuildArgs<'_>) -> SwarfExecutionReturn {
    let before_digest = handoff
        .pins
        .first()
        .map(|p| p.capture_digest.clone())
        .unwrap_or_default();
    let diff_ref = args.patch.as_ref().map(|p| p.diff_sha256.as_str());
    let receipt_payload = serde_json::json!({
        "run_id": &args.run_id,
        "status": args.status,
        "verdict": args.verdict,
        "base_revision": &handoff.project.base_revision,
        "diff_sha256": diff_ref,
        "criteria_results": &args.criteria_results,
        "screenshot_artifacts": &args.screenshot_artifacts,
        "run_transcript": &args.run_transcript,
    });
    let receipt_sha256 = sha256_hex(receipt_payload.to_string().as_bytes());
    let pins = origin_pins(handoff);
    let event_id = format!(
        "evt-{}",
        &sha256_hex(
            format!(
                "{}:{}:{}:{}",
                args.run_id, args.attempt, args.status, receipt_sha256
            )
            .as_bytes()
        )[..16]
    );
    let outbox_event = OutboxEvent {
        schema: OUTBOX_SCHEMA.to_owned(),
        event_id,
        correlation_id: handoff.correlation_id.clone(),
        idempotency_key: handoff.idempotency_key.clone(),
        origin_pins: pins.clone(),
        status: args.status.to_owned(),
        verdict: args.verdict.to_owned(),
        receipt_sha256: receipt_sha256.clone(),
    };
    SwarfExecutionReturn {
        contract: RETURN_CONTRACT.to_owned(),
        contract_version: RETURN_VERSION,
        request_id: handoff.request_id.clone(),
        correlation_id: handoff.correlation_id.clone(),
        idempotency_key: handoff.idempotency_key.clone(),
        run_id: args.run_id,
        attempt: args.attempt,
        max_repairs: handoff.grant.budget.max_repairs,
        origin_pins: pins,
        status: args.status.to_owned(),
        refusal_code: args.refusal_code.map(str::to_owned),
        refusal_reason: args.refusal_reason,
        next_action: args.next_action.to_owned(),
        repository: handoff.project.repository.clone(),
        base_revision: handoff.project.base_revision.clone(),
        verified_revision: args.verified_revision,
        loop_stages: args.loop_stages,
        patch: args.patch,
        screenshot_artifacts: args.screenshot_artifacts,
        run_transcript: args.run_transcript,
        verifier_receipt: VerifierReceipt {
            authority: "molly-verify".to_owned(),
            verdict: args.verdict.to_owned(),
            criteria_results: args.criteria_results,
            before_capture_digest: before_digest,
            after_capture_digest: args.after_capture_digest,
            receipt_sha256,
        },
        outbox_event,
        cost: CostSummary {
            paid_compute: false,
            model_calls: 0,
            tokens_in: 0,
            tokens_out: 0,
            latency_ms: args.latency_ms,
        },
    }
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
        || !is_opaque_id(&handoff.idempotency_key)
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
    let protected: HashSet<&str> = handoff
        .grant
        .protected_files
        .iter()
        .map(String::as_str)
        .collect();
    for allowed in &handoff.grant.allowed_files {
        if protected.contains(allowed.as_str()) {
            return Err((
                "swarf_protected_overlap".to_owned(),
                format!("Allowed file '{allowed}' overlaps protected_files."),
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

fn state_path(state_dir: &Path, idempotency_key: &str) -> PathBuf {
    state_dir
        .join("swarf-handoff")
        .join(format!("{idempotency_key}.json"))
}

fn read_state(
    state_dir: &Path,
    idempotency_key: &str,
) -> Result<Option<SwarfExecutionReturn>, String> {
    let path = state_path(state_dir, idempotency_key);
    if !path.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("Failed reading state: {e}"))?;
    let rec: SwarfExecutionReturn =
        serde_json::from_str(&text).map_err(|e| format!("Corrupt state record: {e}"))?;
    Ok(Some(rec))
}

fn write_state(state_dir: &Path, record: &SwarfExecutionReturn) -> Result<(), String> {
    let path = state_path(state_dir, &record.idempotency_key);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed creating state dir: {e}"))?;
    }
    let text = serde_json::to_string_pretty(record).map_err(|e| e.to_string())?;
    fs::write(&path, text).map_err(|e| format!("Failed writing state: {e}"))
}

fn write_outbox(outbox_dir: Option<&Path>, event: &OutboxEvent) -> Result<(), String> {
    let Some(dir) = outbox_dir else {
        return Ok(());
    };
    fs::create_dir_all(dir).map_err(|e| format!("Failed creating outbox dir: {e}"))?;
    let path = dir.join(format!("{}.json", event.event_id));
    let text = serde_json::to_string_pretty(event).map_err(|e| e.to_string())?;
    fs::write(&path, text).map_err(|e| format!("Failed writing outbox event: {e}"))
}

fn write_bundle(bundle_dir: Option<&Path>, record: &SwarfExecutionReturn) -> Result<(), String> {
    let Some(dir) = bundle_dir else {
        return Ok(());
    };
    fs::create_dir_all(dir).map_err(|e| format!("Failed creating bundle dir: {e}"))?;

    let result_text = serde_json::to_string_pretty(record).map_err(|e| e.to_string())?;
    fs::write(dir.join("result.json"), format!("{result_text}\n"))
        .map_err(|e| format!("Failed writing bundle result.json: {e}"))?;

    let mut lines = Vec::with_capacity(record.run_transcript.len());
    for step in &record.run_transcript {
        lines.push(serde_json::to_string(step).map_err(|e| e.to_string())?);
    }
    let transcript_text = if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    };
    fs::write(dir.join("transcript.jsonl"), transcript_text)
        .map_err(|e| format!("Failed writing bundle transcript.jsonl: {e}"))?;

    let outbox_text =
        serde_json::to_string_pretty(&record.outbox_event).map_err(|e| e.to_string())?;
    fs::write(dir.join("outbox-event.json"), format!("{outbox_text}\n"))
        .map_err(|e| format!("Failed writing bundle outbox-event.json: {e}"))?;

    let shots = [
        record.screenshot_artifacts.before.as_ref(),
        record.screenshot_artifacts.after.as_ref(),
    ];
    for shot in shots.into_iter().flatten() {
        let shot_dir = dir.join("screenshots");
        fs::create_dir_all(&shot_dir)
            .map_err(|e| format!("Failed creating screenshots dir: {e}"))?;
        let dest = shot_dir.join(format!("{}.png", shot.role));
        fs::copy(&shot.path, &dest)
            .map_err(|e| format!("Failed copying screenshot '{}': {e}", shot.path))?;
    }

    Ok(())
}

fn gate_write_execution(
    handoff: &SwarfCommentHandoff,
    workspace: Option<&Path>,
) -> Result<(), (&'static str, String, &'static str)> {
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
        match pin.confirmed_scope.as_deref() {
            Some("usage" | "definition") => {}
            _ => {
                return Err((
                    "unresolved_write_scope",
                    format!(
                        "Pin '{}' lacks a confirmed usage or definition scope; Molly refuses unresolved writes.",
                        pin.pin_id
                    ),
                    "Confirm usage vs definition scope in Swarf or run Merry investigation first.",
                ));
            }
        }
        if let Some(root) = workspace {
            for cand in &pin.source_candidates {
                let full = root.join(&cand.file);
                let bytes = fs::read(&full).map_err(|_| {
                    (
                        "missing_source_file",
                        format!(
                            "Workspace is missing candidate source file '{}'.",
                            cand.file
                        ),
                        "Verify repository checkout and re-resolve pin source mapping.",
                    )
                })?;
                let actual = sha256_hex(&bytes);
                if actual != cand.sha256 {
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
    }

    Ok(())
}

fn intake(
    handoff: &SwarfCommentHandoff,
    workspace: Option<&Path>,
    before_png: Option<&Path>,
    state_dir: Option<&Path>,
    outbox_dir: Option<&Path>,
    bundle_dir: Option<&Path>,
) -> Result<(SwarfExecutionReturn, u8), String> {
    if let Some(dir) = state_dir
        && let Some(existing) = read_state(dir, &handoff.idempotency_key)?
    {
        return Ok((existing, 0));
    }

    let run_id = deterministic_run_id(handoff);
    let mut transcript = Vec::new();
    push_step(
        &mut transcript,
        "intake",
        "validate_handoff",
        "pass",
        format!(
            "Validated {HANDOFF_CONTRACT} v{HANDOFF_VERSION} for {}.",
            handoff.request_id
        ),
        Vec::new(),
    );

    let mut screenshots = ScreenshotBundle::default();
    if let Some(path) = before_png {
        let expected = handoff.pins.first().map(|p| p.capture_digest.as_str());
        match verify_png_artifact("before", path, expected) {
            Ok(art) => {
                push_step(
                    &mut transcript,
                    "evidence_verify",
                    "verify_before_screenshot",
                    "pass",
                    format!("Verified before PNG screenshot ({} bytes).", art.bytes),
                    vec![art.sha256.clone()],
                );
                screenshots.before = Some(art);
            }
            Err((code, reason, next)) => {
                push_step(
                    &mut transcript,
                    "evidence_verify",
                    "verify_before_screenshot",
                    "fail",
                    &reason,
                    Vec::new(),
                );
                let rec = build_return(
                    handoff,
                    ReturnBuildArgs {
                        run_id,
                        attempt: 0,
                        status: "refused",
                        refusal_code: Some(code),
                        refusal_reason: Some(reason),
                        next_action: next,
                        verified_revision: None,
                        loop_stages: LoopStages {
                            identify_checked: true,
                            red_materialized: false,
                            oracle_protected: true,
                            green_verified: false,
                        },
                        patch: None,
                        screenshot_artifacts: screenshots,
                        run_transcript: transcript,
                        verdict: "BLOCKED",
                        criteria_results: Vec::new(),
                        after_capture_digest: None,
                        latency_ms: 0,
                    },
                );
                if let Some(dir) = state_dir {
                    write_state(dir, &rec)?;
                }
                write_outbox(outbox_dir, &rec.outbox_event)?;
                write_bundle(bundle_dir, &rec)?;
                return Ok((rec, 1));
            }
        }
    }

    let (record, exit_code) = if !handoff.explicit_dispatch
        || handoff.execution_mode == "attach_only"
    {
        push_step(
            &mut transcript,
            "dispatch_gate",
            "explicit_dispatch_check",
            "skipped",
            "Attach-only or explicit_dispatch=false; execution skipped.",
            Vec::new(),
        );
        (
            build_return(
                handoff,
                ReturnBuildArgs {
                    run_id,
                    attempt: 0,
                    status: "attached_only",
                    refusal_code: None,
                    refusal_reason: None,
                    next_action: "Explicitly dispatch Implement when ready; saving or attaching never executes.",
                    verified_revision: None,
                    loop_stages: LoopStages {
                        identify_checked: false,
                        red_materialized: false,
                        oracle_protected: true,
                        green_verified: false,
                    },
                    patch: None,
                    screenshot_artifacts: screenshots,
                    run_transcript: transcript,
                    verdict: "NOT_RUN",
                    criteria_results: Vec::new(),
                    after_capture_digest: None,
                    latency_ms: 0,
                },
            ),
            0,
        )
    } else if let Err((code, reason, next)) = gate_write_execution(handoff, workspace) {
        push_step(
            &mut transcript,
            "pre_exec_gate",
            "verify_scope_and_workspace",
            "fail",
            &reason,
            Vec::new(),
        );
        (
            build_return(
                handoff,
                ReturnBuildArgs {
                    run_id,
                    attempt: 0,
                    status: "refused",
                    refusal_code: Some(code),
                    refusal_reason: Some(reason),
                    next_action: next,
                    verified_revision: None,
                    loop_stages: LoopStages {
                        identify_checked: true,
                        red_materialized: false,
                        oracle_protected: true,
                        green_verified: false,
                    },
                    patch: None,
                    screenshot_artifacts: screenshots,
                    run_transcript: transcript,
                    verdict: "BLOCKED",
                    criteria_results: Vec::new(),
                    after_capture_digest: None,
                    latency_ms: 0,
                },
            ),
            1,
        )
    } else {
        push_step(
            &mut transcript,
            "pre_exec_gate",
            "verify_scope_and_workspace",
            "pass",
            "Verified grant, confirmed scope, revision, and workspace source digests.",
            Vec::new(),
        );
        (
            build_return(
                handoff,
                ReturnBuildArgs {
                    run_id,
                    attempt: 1,
                    status: "not_run",
                    refusal_code: None,
                    refusal_reason: None,
                    next_action: "Bounded Molly intake accepted; execute RED->GREEN patch and submit to verify-return.",
                    verified_revision: Some(handoff.project.base_revision.clone()),
                    loop_stages: LoopStages {
                        identify_checked: true,
                        red_materialized: false,
                        oracle_protected: true,
                        green_verified: false,
                    },
                    patch: None,
                    screenshot_artifacts: screenshots,
                    run_transcript: transcript,
                    verdict: "NOT_RUN",
                    criteria_results: Vec::new(),
                    after_capture_digest: None,
                    latency_ms: 0,
                },
            ),
            0,
        )
    };

    if let Some(dir) = state_dir {
        write_state(dir, &record)?;
    }
    write_outbox(outbox_dir, &record.outbox_event)?;
    write_bundle(bundle_dir, &record)?;
    Ok((record, exit_code))
}

#[allow(clippy::too_many_arguments)]
fn verify_return(
    handoff: &SwarfCommentHandoff,
    patch: &PatchEvidenceInput,
    workspace: Option<&Path>,
    before_png: Option<&Path>,
    after_png: Option<&Path>,
    state_dir: Option<&Path>,
    outbox_dir: Option<&Path>,
    bundle_dir: Option<&Path>,
) -> Result<(SwarfExecutionReturn, u8), String> {
    let existing = match state_dir {
        Some(dir) => read_state(dir, &handoff.idempotency_key)?,
        None => None,
    };
    let run_id = existing
        .as_ref()
        .map(|r| r.run_id.clone())
        .unwrap_or_else(|| deterministic_run_id(handoff));
    let attempt = existing.as_ref().map(|r| r.attempt.max(1)).unwrap_or(1);
    let mut transcript = existing
        .as_ref()
        .map(|r| r.run_transcript.clone())
        .unwrap_or_default();
    let mut screenshots = existing
        .as_ref()
        .map(|r| r.screenshot_artifacts.clone())
        .unwrap_or_default();

    if let Err((code, reason, next)) = gate_write_execution(handoff, workspace) {
        push_step(
            &mut transcript,
            "verify_gate",
            "recheck_workspace",
            "fail",
            &reason,
            Vec::new(),
        );
        let rec = build_return(
            handoff,
            ReturnBuildArgs {
                run_id,
                attempt,
                status: "refused",
                refusal_code: Some(code),
                refusal_reason: Some(reason),
                next_action: next,
                verified_revision: None,
                loop_stages: LoopStages {
                    identify_checked: true,
                    red_materialized: patch.red_materialized,
                    oracle_protected: true,
                    green_verified: false,
                },
                patch: None,
                screenshot_artifacts: screenshots,
                run_transcript: transcript,
                verdict: "BLOCKED",
                criteria_results: Vec::new(),
                after_capture_digest: patch.after_capture_digest.clone(),
                latency_ms: patch.latency_ms,
            },
        );
        if let Some(dir) = state_dir {
            write_state(dir, &rec)?;
        }
        write_outbox(outbox_dir, &rec.outbox_event)?;
        write_bundle(bundle_dir, &rec)?;
        return Ok((rec, 1));
    }

    if let Some(path) = before_png {
        let expected = handoff.pins.first().map(|p| p.capture_digest.as_str());
        match verify_png_artifact("before", path, expected) {
            Ok(art) => {
                push_step(
                    &mut transcript,
                    "evidence_verify",
                    "verify_before_screenshot",
                    "pass",
                    format!("Verified before PNG screenshot ({} bytes).", art.bytes),
                    vec![art.sha256.clone()],
                );
                screenshots.before = Some(art);
            }
            Err((code, reason, next)) => {
                push_step(
                    &mut transcript,
                    "evidence_verify",
                    "verify_before_screenshot",
                    "fail",
                    &reason,
                    Vec::new(),
                );
                let rec = build_return(
                    handoff,
                    ReturnBuildArgs {
                        run_id,
                        attempt,
                        status: "refused",
                        refusal_code: Some(code),
                        refusal_reason: Some(reason),
                        next_action: next,
                        verified_revision: None,
                        loop_stages: LoopStages {
                            identify_checked: true,
                            red_materialized: patch.red_materialized,
                            oracle_protected: true,
                            green_verified: false,
                        },
                        patch: None,
                        screenshot_artifacts: screenshots,
                        run_transcript: transcript,
                        verdict: "FAIL",
                        criteria_results: patch.criteria_results.clone(),
                        after_capture_digest: patch.after_capture_digest.clone(),
                        latency_ms: patch.latency_ms,
                    },
                );
                if let Some(dir) = state_dir {
                    write_state(dir, &rec)?;
                }
                write_outbox(outbox_dir, &rec.outbox_event)?;
                write_bundle(bundle_dir, &rec)?;
                return Ok((rec, 1));
            }
        }
    }

    if let Some(path) = after_png {
        match verify_png_artifact("after", path, patch.after_capture_digest.as_deref()) {
            Ok(art) => {
                push_step(
                    &mut transcript,
                    "evidence_verify",
                    "verify_after_screenshot",
                    "pass",
                    format!("Verified after PNG screenshot ({} bytes).", art.bytes),
                    vec![art.sha256.clone()],
                );
                screenshots.after = Some(art);
            }
            Err((code, reason, next)) => {
                push_step(
                    &mut transcript,
                    "evidence_verify",
                    "verify_after_screenshot",
                    "fail",
                    &reason,
                    Vec::new(),
                );
                let rec = build_return(
                    handoff,
                    ReturnBuildArgs {
                        run_id,
                        attempt,
                        status: "refused",
                        refusal_code: Some(code),
                        refusal_reason: Some(reason),
                        next_action: next,
                        verified_revision: None,
                        loop_stages: LoopStages {
                            identify_checked: true,
                            red_materialized: patch.red_materialized,
                            oracle_protected: true,
                            green_verified: false,
                        },
                        patch: None,
                        screenshot_artifacts: screenshots,
                        run_transcript: transcript,
                        verdict: "FAIL",
                        criteria_results: patch.criteria_results.clone(),
                        after_capture_digest: patch.after_capture_digest.clone(),
                        latency_ms: patch.latency_ms,
                    },
                );
                if let Some(dir) = state_dir {
                    write_state(dir, &rec)?;
                }
                write_outbox(outbox_dir, &rec.outbox_event)?;
                write_bundle(bundle_dir, &rec)?;
                return Ok((rec, 1));
            }
        }
    }

    let allowed: HashSet<&str> = handoff
        .grant
        .allowed_files
        .iter()
        .map(String::as_str)
        .collect();
    let protected: HashSet<&str> = handoff
        .grant
        .protected_files
        .iter()
        .map(String::as_str)
        .collect();

    let mut protected_untouched = true;
    let mut within_allowed = true;
    for file in &patch.touched_files {
        if !is_safe_relative_path(file) || !allowed.contains(file.as_str()) {
            within_allowed = false;
        }
        if protected.contains(file.as_str()) {
            protected_untouched = false;
        }
    }

    let diff_sha256 = sha256_hex(patch.diff_text.as_bytes());
    let summary = PatchSummary {
        diff_sha256: diff_sha256.clone(),
        touched_files: patch.touched_files.clone(),
        within_allowed_scope: within_allowed,
        protected_files_untouched: protected_untouched,
        repo_clean: patch.repo_clean,
    };

    if !protected_untouched {
        push_step(
            &mut transcript,
            "oracle_guard",
            "check_protected_files",
            "fail",
            "Patch touched a protected file.",
            vec![diff_sha256],
        );
        let rec = build_return(
            handoff,
            ReturnBuildArgs {
                run_id,
                attempt,
                status: "refused",
                refusal_code: Some("protected_file_edit"),
                refusal_reason: Some(
                    "Patch modified a protected file (test oracle or guarded policy).".to_owned(),
                ),
                next_action: "Revert edits to protected files and produce a scoped source patch.",
                verified_revision: None,
                loop_stages: LoopStages {
                    identify_checked: true,
                    red_materialized: patch.red_materialized,
                    oracle_protected: false,
                    green_verified: false,
                },
                patch: Some(summary),
                screenshot_artifacts: screenshots,
                run_transcript: transcript,
                verdict: "FAIL",
                criteria_results: patch.criteria_results.clone(),
                after_capture_digest: patch.after_capture_digest.clone(),
                latency_ms: patch.latency_ms,
            },
        );
        if let Some(dir) = state_dir {
            write_state(dir, &rec)?;
        }
        write_outbox(outbox_dir, &rec.outbox_event)?;
        write_bundle(bundle_dir, &rec)?;
        return Ok((rec, 1));
    }

    if !within_allowed {
        push_step(
            &mut transcript,
            "scope_guard",
            "check_allowed_files",
            "fail",
            "Patch touched files outside allowed_files.",
            vec![diff_sha256],
        );
        let rec = build_return(
            handoff,
            ReturnBuildArgs {
                run_id,
                attempt,
                status: "refused",
                refusal_code: Some("out_of_scope_edit"),
                refusal_reason: Some("Patch touched files outside grant.allowed_files.".to_owned()),
                next_action: "Constrain edits strictly to grant.allowed_files.",
                verified_revision: None,
                loop_stages: LoopStages {
                    identify_checked: true,
                    red_materialized: patch.red_materialized,
                    oracle_protected: true,
                    green_verified: false,
                },
                patch: Some(summary),
                screenshot_artifacts: screenshots,
                run_transcript: transcript,
                verdict: "FAIL",
                criteria_results: patch.criteria_results.clone(),
                after_capture_digest: patch.after_capture_digest.clone(),
                latency_ms: patch.latency_ms,
            },
        );
        if let Some(dir) = state_dir {
            write_state(dir, &rec)?;
        }
        write_outbox(outbox_dir, &rec.outbox_event)?;
        write_bundle(bundle_dir, &rec)?;
        return Ok((rec, 1));
    }

    push_step(
        &mut transcript,
        "scope_guard",
        "check_patch_bounds",
        "pass",
        "Patch is within allowed_files and leaves protected_files untouched.",
        vec![diff_sha256],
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
                Some("Independent verification requires materialized RED and a clean target repository.".to_owned()),
                "Ensure meaningful RED and clean target repo state before verification.",
                false,
                1,
            )
        } else if any_fail {
            (
                "failed",
                "FAIL",
                Some("criteria_failed"),
                Some(
                    "One or more frozen acceptance criteria failed independent verification."
                        .to_owned(),
                ),
                "Inspect failed criteria and retry within bounded repair budget.",
                false,
                1,
            )
        } else if any_missing_or_not_run {
            (
                "not_run",
                "NOT_RUN",
                Some("missing_criterion_evidence"),
                Some("One or more frozen acceptance criteria lack independent verification evidence; execution completion is not acceptance.".to_owned()),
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
        &mut transcript,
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

    let rec = build_return(
        handoff,
        ReturnBuildArgs {
            run_id,
            attempt,
            status,
            refusal_code,
            refusal_reason,
            next_action,
            verified_revision: Some(handoff.project.base_revision.clone()),
            loop_stages: LoopStages {
                identify_checked: true,
                red_materialized: patch.red_materialized,
                oracle_protected: true,
                green_verified: green_ok,
            },
            patch: Some(summary),
            screenshot_artifacts: screenshots,
            run_transcript: transcript,
            verdict,
            criteria_results: normalized_results,
            after_capture_digest: patch.after_capture_digest.clone(),
            latency_ms: patch.latency_ms,
        },
    );

    if let Some(dir) = state_dir {
        write_state(dir, &rec)?;
    }
    write_outbox(outbox_dir, &rec.outbox_event)?;
    write_bundle(bundle_dir, &rec)?;
    Ok((rec, exit_code))
}

fn transition_state(
    action: &str,
    state_dir: &Path,
    key: &str,
    outbox_dir: Option<&Path>,
    bundle_dir: Option<&Path>,
) -> Result<(SwarfExecutionReturn, u8), String> {
    let mut rec = read_state(state_dir, key)?
        .ok_or_else(|| format!("No canonical Swarf run found for idempotency_key '{key}'."))?;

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
            if rec.status == "interrupted" {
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
            }
            0
        }
        "cancel" => {
            rec.status = "cancelled".to_owned();
            rec.verifier_receipt.verdict = "NOT_RUN".to_owned();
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
        "retry" => {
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
                rec.attempt += 1;
                rec.status = "not_run".to_owned();
                rec.refusal_code = None;
                rec.refusal_reason = None;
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
        _ => return Err(format!("Unknown swarf-handoff action '{action}'.")),
    };

    rec.outbox_event.status = rec.status.clone();
    rec.outbox_event.verdict = rec.verifier_receipt.verdict.clone();
    write_state(state_dir, &rec)?;
    write_outbox(outbox_dir, &rec.outbox_event)?;
    write_bundle(bundle_dir, &rec)?;
    Ok((rec, exit_code))
}

fn redact_output(value: &Value, workspace: Option<&str>) -> Result<String, String> {
    let redactor = Redaction::new();
    let clean = redactor
        .value(value, workspace)
        .map_err(|e| e.to_string())?;
    serde_json::to_string_pretty(&clean).map_err(|e| e.to_string())
}

/// Entrypoint for `molly-core swarf-handoff <subcommand>`.
pub fn run(args: &[&str]) -> Result<(String, u8), String> {
    let Some((&sub, rest)) = args.split_first() else {
        return Err("Usage: molly-core swarf-handoff <intake|verify-return|interrupt|resume|cancel|retry> ...".to_owned());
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
    let state_path_opt = parsed.value("state").map(Path::new);
    let outbox_path_opt = parsed.value("outbox").map(Path::new);
    let bundle_path_opt = parsed.value("bundle").map(Path::new);
    let before_png_opt = parsed.value("before-screenshot").map(Path::new);
    let after_png_opt = parsed.value("after-screenshot").map(Path::new);

    match sub {
        "intake" => {
            let input_path = parsed
                .value("input")
                .ok_or("swarf-handoff intake requires --input <handoff.json>")?;
            let raw = fs::read_to_string(input_path)
                .map_err(|e| format!("Could not read '{input_path}': {e}"))?;
            match parse_handoff(&raw) {
                Ok(handoff) => {
                    let (rec, code) = intake(
                        &handoff,
                        workspace_path,
                        before_png_opt,
                        state_path_opt,
                        outbox_path_opt,
                        bundle_path_opt,
                    )?;
                    let val = serde_json::to_value(&rec).map_err(|e| e.to_string())?;
                    Ok((redact_output(&val, workspace)?, code))
                }
                Err((code, reason)) => {
                    let val = serde_json::json!({
                        "contract": RETURN_CONTRACT,
                        "contract_version": RETURN_VERSION,
                        "status": "refused",
                        "refusal_code": code,
                        "refusal_reason": reason,
                        "cost": { "paid_compute": false, "model_calls": 0, "tokens_in": 0, "tokens_out": 0, "latency_ms": 0 },
                    });
                    Ok((redact_output(&val, workspace)?, 1))
                }
            }
        }
        "verify-return" => {
            let input_path = parsed
                .value("input")
                .ok_or("swarf-handoff verify-return requires --input <handoff.json>")?;
            let patch_path = parsed
                .value("patch")
                .ok_or("swarf-handoff verify-return requires --patch <patch.json>")?;
            let raw = fs::read_to_string(input_path)
                .map_err(|e| format!("Could not read '{input_path}': {e}"))?;
            let patch_raw = fs::read_to_string(patch_path)
                .map_err(|e| format!("Could not read '{patch_path}': {e}"))?;
            let handoff = match parse_handoff(&raw) {
                Ok(h) => h,
                Err((code, reason)) => {
                    let val = serde_json::json!({
                        "contract": RETURN_CONTRACT,
                        "contract_version": RETURN_VERSION,
                        "status": "refused",
                        "refusal_code": code,
                        "refusal_reason": reason,
                    });
                    return Ok((redact_output(&val, workspace)?, 1));
                }
            };
            let patch: PatchEvidenceInput = serde_json::from_str(&patch_raw)
                .map_err(|e| format!("Invalid patch evidence JSON: {e}"))?;
            let (rec, code) = verify_return(
                &handoff,
                &patch,
                workspace_path,
                before_png_opt,
                after_png_opt,
                state_path_opt,
                outbox_path_opt,
                bundle_path_opt,
            )?;
            let val = serde_json::to_value(&rec).map_err(|e| e.to_string())?;
            Ok((redact_output(&val, workspace)?, code))
        }
        "interrupt" | "resume" | "cancel" | "retry" => {
            let state_dir = state_path_opt
                .ok_or_else(|| format!("swarf-handoff {sub} requires --state <dir>"))?;
            let key = parsed
                .value("key")
                .ok_or_else(|| format!("swarf-handoff {sub} requires --key <idempotency_key>"))?;
            let (rec, code) =
                transition_state(sub, state_dir, key, outbox_path_opt, bundle_path_opt)?;
            let val = serde_json::to_value(&rec).map_err(|e| e.to_string())?;
            Ok((redact_output(&val, workspace)?, code))
        }
        other => Err(format!(
            "Unknown swarf-handoff subcommand '{other}'. Expected intake, verify-return, interrupt, resume, cancel, or retry."
        )),
    }
}
