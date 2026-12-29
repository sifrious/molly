//! Frozen visual origin data for an existing standalone task.
//!
//! The caller supplies the grant binding separately. Loading an origin starts no run,
//! grants no permission and reads no capture or source asset.

use std::collections::BTreeSet;
use std::path::Path;

use molly_verify::sha256_hex;
use serde::Deserialize;
use serde_json::Value;

use crate::{RunError, Task, load_task, wrong_path};

/// Maximum origin document size before parsing.
pub const MAX_ORIGIN_BYTES: usize = 262_144;

/// Values from the caller's existing authorization and frozen submission record.
/// Never construct this binding from the origin being checked.
pub struct Binding<'a> {
    pub payload_sha256: &'a str,
    pub actor_ref: &'a str,
    pub grant_ref: &'a str,
    pub tenant_ref: &'a str,
    pub project_ref: &'a str,
    pub repository_ref: &'a str,
    pub workspace_ref: &'a str,
    pub base_revision: &'a str,
}

/// Intake data checked through the ordinary task loader. Execution remains unavailable.
pub struct VisualIntake {
    pub task: Task,
    pub task_bytes: Vec<u8>,
    pub origin: Origin,
}

impl VisualIntake {
    /// Intake validates data only. No execution or verifier has run.
    #[must_use]
    pub fn execution_status(&self) -> &'static str {
        "NOT_RUN"
    }

    /// Artifact handles and hashes are claims until an authorized resolver checks the bytes.
    #[must_use]
    pub fn evidence_verified(&self) -> bool {
        false
    }

    /// The current task contract cannot bind the sidecar's complete resource budget.
    /// A caller must resolve this blocker before exposing execution.
    #[must_use]
    pub fn execution_blocker(&self) -> &'static str {
        "visual_budget_not_bound"
    }
}

/// A portable origin sidecar. Comments and evidence are untrusted data.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Origin {
    pub contract: String,
    pub contract_version: u32,
    pub submission_id: String,
    pub intent_id: String,
    pub correlation_id: String,
    pub actor_ref: String,
    pub grant_ref: String,
    pub tenant_ref: String,
    pub project_ref: String,
    pub repository_ref: String,
    pub workspace_ref: String,
    pub base_revision: String,
    pub mode: String,
    pub desired_result: String,
    pub pin_revisions: Vec<Pin>,
    pub criteria: Vec<Criterion>,
    pub allowed_files: Vec<String>,
    pub protected_files: Vec<String>,
    pub evidence: Vec<Evidence>,
    pub evidence_policy: String,
    pub budget: Budget,
    pub policy: Policy,
    pub payload_sha256: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub pin_ref: String,
    pub comment_revision_ref: String,
    pub comment: String,
    pub capture_ref: String,
    pub capture_sha256: String,
    pub pin_sha256: String,
    pub source_revision: String,
    pub confirmed_scope: String,
    pub source: Option<Source>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub file: String,
    pub start_line: u64,
    pub end_line: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Criterion {
    pub id: String,
    pub description: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub r#ref: String,
    pub sha256: String,
    pub kind: String,
    pub available: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    pub timeout_seconds: u64,
    pub max_candidates: u64,
    pub max_repairs_per_candidate: u64,
    pub max_model_calls: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub local_only: bool,
    pub metered: bool,
    pub allow_fallback: bool,
}

fn refused(message: &str) -> RunError {
    RunError::Task(format!("visual_origin_refused: {message}"))
}

/// Load an ordinary task, then check an origin sidecar without starting execution.
///
/// # Errors
/// Returns the existing task error, or `visual_origin_refused` for an invalid binding.
pub fn load_visual_task(
    task_path: &Path,
    origin_path: &Path,
    binding: &Binding<'_>,
) -> Result<VisualIntake, RunError> {
    let (task, task_bytes) = load_task(task_path)?;
    let mut file = std::fs::File::open(origin_path)
        .map_err(|_| refused("The origin file could not be opened."))?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(
            std::io::Read::by_ref(&mut file),
            MAX_ORIGIN_BYTES as u64 + 1,
        ),
        &mut bytes,
    )
    .map_err(|_| refused("The origin file could not be read."))?;
    let origin = validate(&bytes, &task, binding)?;
    Ok(VisualIntake {
        task,
        task_bytes,
        origin,
    })
}

/// Check a sidecar against an existing task and trusted caller binding.
///
/// Only explicit implementation with sufficient source evidence is supported. Investigation
/// and sequential handoff need their own approved result boundary. Pixel input is unavailable.
/// The returned budget is data the caller must enforce before starting a run.
///
/// # Errors
/// Returns `visual_origin_refused` on a malformed, stale, changed or unsupported origin.
pub fn validate(bytes: &[u8], task: &Task, binding: &Binding<'_>) -> Result<Origin, RunError> {
    if bytes.len() > MAX_ORIGIN_BYTES {
        return Err(refused("The origin exceeds 262144 bytes."));
    }
    let origin: Origin = serde_json::from_slice(bytes)
        .map_err(|_| refused("The origin has invalid, duplicate or unknown fields."))?;
    if origin.contract != "sifrious.swarf-work-origin" || origin.contract_version != 1 {
        return Err(refused("The origin contract version is unsupported."));
    }
    let value: Value =
        serde_json::from_slice(bytes).map_err(|_| refused("The origin is not JSON."))?;
    let digest = payload_digest(value)?;
    if !is_digest(binding.payload_sha256)
        || origin.payload_sha256 != digest
        || digest != binding.payload_sha256
    {
        return Err(refused(
            "The origin digest does not match the frozen submission.",
        ));
    }
    for (received, trusted) in [
        (origin.actor_ref.as_str(), binding.actor_ref),
        (origin.grant_ref.as_str(), binding.grant_ref),
        (origin.tenant_ref.as_str(), binding.tenant_ref),
        (origin.project_ref.as_str(), binding.project_ref),
        (origin.repository_ref.as_str(), binding.repository_ref),
        (origin.workspace_ref.as_str(), binding.workspace_ref),
    ] {
        if !valid_ref(received) || received != trusted {
            return Err(refused(
                "The origin does not match the caller's grant or target.",
            ));
        }
    }
    if ![
        &origin.submission_id,
        &origin.intent_id,
        &origin.correlation_id,
    ]
    .into_iter()
    .all(|id| valid_ref(id))
        || task.id != origin.intent_id
        || task.description != origin.desired_result
        || !valid_text(&origin.desired_result, 16_000)
    {
        return Err(refused("The task does not match the frozen intent."));
    }
    if origin.base_revision.len() != 40
        || !molly_verify::is_full_id(&origin.base_revision)
        || task.revision.as_deref() != Some(origin.base_revision.as_str())
        || origin.base_revision != binding.base_revision
    {
        return Err(refused(
            "The task does not pin the origin's exact base revision.",
        ));
    }
    if origin.mode != "implement" {
        return Err(refused(
            "Only explicit implementation is accepted. A sequential request needs a frozen approved investigation result.",
        ));
    }
    if origin.evidence_policy != "source-sufficient" {
        return Err(refused(
            "The standalone visual adapter cannot consume pixels. Source evidence must be explicitly sufficient.",
        ));
    }
    if !origin.policy.local_only || origin.policy.metered || origin.policy.allow_fallback {
        return Err(refused(
            "The origin must require local execution without metering or fallback.",
        ));
    }
    let budget = &origin.budget;
    if !(1..=3600).contains(&budget.timeout_seconds)
        || !(1..=3).contains(&budget.max_candidates)
        || budget.max_repairs_per_candidate > 2
        || budget.max_model_calls > 16
    {
        return Err(refused("The origin exceeds the supported finite budget."));
    }
    if !same_paths(&origin.allowed_files, &task.authorized_files)
        || !same_paths(&origin.protected_files, &task.protected)
        || origin.allowed_files.iter().any(|allowed| {
            origin
                .protected_files
                .iter()
                .any(|protected| allowed.eq_ignore_ascii_case(protected))
        })
    {
        return Err(refused(
            "The task's allowed or protected files differ from the frozen scope.",
        ));
    }
    check_criteria(&origin, task)?;
    check_pins(&origin)?;
    check_evidence(&origin)?;
    Ok(origin)
}

fn valid_text(value: &str, maximum: usize) -> bool {
    !value.trim().is_empty()
        && value.len() <= maximum
        && !value
            .bytes()
            .any(|byte| matches!(byte, 0..=8 | 11 | 12 | 14..=31))
}

fn valid_ref(value: &str) -> bool {
    let Some((kind, id)) = value.split_once(':') else {
        return false;
    };
    !kind.is_empty()
        && kind.as_bytes()[0].is_ascii_lowercase()
        && kind
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        && !id.is_empty()
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && value.len() <= 256
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._:@/-".contains(&c))
}

fn is_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn visual_path(path: &str) -> bool {
    path.len() <= 1024
        && wrong_path(path).is_none()
        && !path.starts_with('-')
        && !path.ends_with('/')
        && !path.contains("//")
        && !path
            .split('/')
            .any(|part| part.eq_ignore_ascii_case(".git"))
        && !path
            .bytes()
            .any(|c| c <= b' ' || c == 127 || b"\\:*?[]".contains(&c))
}

fn same_paths(origin: &[String], task: &[String]) -> bool {
    let paths: BTreeSet<_> = origin.iter().collect();
    let folded: BTreeSet<_> = origin
        .iter()
        .map(|path| path.to_ascii_lowercase())
        .collect();
    paths.len() == origin.len()
        && folded.len() == origin.len()
        && origin.len() <= 128
        && origin.iter().all(|path| visual_path(path))
        && paths == task.iter().collect()
}

fn check_criteria(origin: &Origin, task: &Task) -> Result<(), RunError> {
    let criteria = &origin.criteria;
    let mut ids = BTreeSet::new();
    if criteria.is_empty()
        || criteria.len() > 64
        || criteria.iter().any(|criterion| {
            !valid_ref(&criterion.id)
                || !ids.insert(&criterion.id)
                || !valid_text(&criterion.description, 4000)
        })
        || criteria
            .iter()
            .map(|criterion| &criterion.description)
            .collect::<Vec<_>>()
            != task.acceptance.iter().collect::<Vec<_>>()
    {
        return Err(refused(
            "The task's acceptance criteria differ from the frozen criteria.",
        ));
    }
    Ok(())
}

fn check_pins(origin: &Origin) -> Result<(), RunError> {
    let mut pins = BTreeSet::new();
    let mut comments = BTreeSet::new();
    if origin.pin_revisions.is_empty() || origin.pin_revisions.len() > 32 {
        return Err(refused("Select between one and 32 pin revisions."));
    }
    for pin in &origin.pin_revisions {
        if !valid_ref(&pin.pin_ref)
            || !valid_ref(&pin.comment_revision_ref)
            || !valid_ref(&pin.capture_ref)
            || !pins.insert(&pin.pin_ref)
            || !comments.insert(&pin.comment_revision_ref)
            || !valid_text(&pin.comment, 16_000)
            || !is_digest(&pin.capture_sha256)
            || !is_digest(&pin.pin_sha256)
            || pin.source_revision != origin.base_revision
        {
            return Err(refused(
                "A pin has invalid identity, digest, comment or source revision.",
            ));
        }
        let Some(source) = &pin.source else {
            return Err(refused(
                "Implementation requires confirmed source for every pin.",
            ));
        };
        if !matches!(pin.confirmed_scope.as_str(), "usage" | "definition")
            || !visual_path(&source.file)
            || !origin.allowed_files.contains(&source.file)
            || source.start_line == 0
            || source.end_line < source.start_line
            || source.end_line > 10_000_000
        {
            return Err(refused(
                "A pin has unresolved source or exceeds the approved file scope.",
            ));
        }
    }
    Ok(())
}

fn check_evidence(origin: &Origin) -> Result<(), RunError> {
    let mut refs = BTreeSet::new();
    if origin.evidence.is_empty()
        || origin.evidence.len() > 128
        || origin.evidence.iter().any(|evidence| {
            !valid_ref(&evidence.r#ref)
                || !refs.insert(&evidence.r#ref)
                || !is_digest(&evidence.sha256)
                || !matches!(
                    evidence.kind.as_str(),
                    "capture" | "source" | "documentation"
                )
        })
        || !origin
            .evidence
            .iter()
            .any(|evidence| evidence.kind == "source" && evidence.available)
    {
        return Err(refused(
            "The origin needs valid unique evidence and available source evidence.",
        ));
    }
    for pin in &origin.pin_revisions {
        if origin.evidence.iter().any(|evidence| {
            evidence.r#ref == pin.capture_ref
                && (evidence.kind != "capture" || evidence.sha256 != pin.capture_sha256)
        }) {
            return Err(refused(
                "A pin's capture digest does not match its evidence reference.",
            ));
        }
    }
    Ok(())
}

/// Canonical SHA-256 of an origin value, excluding `payload_sha256`.
/// Object keys sort recursively. Array order remains significant. Floats are refused.
///
/// # Errors
/// Returns `visual_origin_refused` for non-object input or floating point numbers.
pub fn payload_digest(mut value: Value) -> Result<String, RunError> {
    value
        .as_object_mut()
        .ok_or_else(|| refused("The origin is not an object."))?
        .remove("payload_sha256");
    let canonical = canonical(value)?;
    let bytes = serde_json::to_vec(&canonical)
        .map_err(|_| refused("The origin could not be serialized."))?;
    Ok(sha256_hex(&bytes))
}

fn canonical(value: Value) -> Result<Value, RunError> {
    match value {
        Value::Object(fields) => {
            let fields: std::collections::BTreeMap<_, _> = fields.into_iter().collect();
            let mut sorted = serde_json::Map::new();
            for (key, value) in fields {
                sorted.insert(key, canonical(value)?);
            }
            Ok(Value::Object(sorted))
        }
        Value::Array(values) => values
            .into_iter()
            .map(canonical)
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        Value::Number(ref number) if number.is_f64() => {
            Err(refused("The origin cannot contain floating point numbers."))
        }
        value => Ok(value),
    }
}
