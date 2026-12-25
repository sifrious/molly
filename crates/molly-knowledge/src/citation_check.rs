//! Shared deterministic citation checker and abstention verifier over v2 evidence packs
//! (`molly.evidence_pack.v2`) for Ask, Plan, and Execute modes (MME-9606 / MME-9525).
//!
//! Adopts the shared `merry-answer-check-1` contract semantics (claims, cited claims, uncited
//! claims, declared gaps, `verified` / `unverified` / `withheld` citation resolution states,
//! citation coverage, and the `no_answer_found` abstention outcome) without cross-repo package
//! imports or model-based citation judgment.
//!
//! Note: valid citation resolution proves pointer integrity, source availability, and version
//! compatibility; it does not by itself establish semantic entailment.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::evidence::{EvidenceItem, EvidenceMode, EvidencePack};
use crate::namespaces::{GraphNamespace, SourceStatus, VersionCompatibility};

/// Canonical schema identifier for Molly's citation-check reports.
pub const CITATION_CHECK_CONTRACT: &str = "molly.citation_check.v1";

/// Shared cross-repo answer-check contract compatibility identifier (MME-9606).
pub const SHARED_ANSWER_CHECK_COMPAT: &str = "merry-answer-check-1";

/// Computes lowercase hex SHA-256 of UTF-8 content bytes (matching `framework_docs.rs`).
pub fn content_sha256(content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    format!("{:x}", hasher.finalize())
}

/// Citation surface kind covering path:line, graph edge, vault note, URL, framework doc, and work items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CitationKind {
    PathLine,
    GraphEdge,
    VaultNote,
    Url,
    FrameworkDoc,
    WorkItem,
    Other,
}

/// Resolution state for a single citation pointer against the frozen `EvidencePack`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CitationResolutionState {
    Verified,
    Unverified,
    Withheld,
}

/// Overall deterministic verdict of a citation check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckVerdict {
    /// Every claim is cited and resolved against valid, available, compatible evidence.
    Pass,
    /// Explicit `no_answer_found` abstention was accepted.
    NoAnswerFound,
    /// Verification failed closed.
    Fail,
}

impl CheckVerdict {
    /// Returns true when the response is accepted (`Pass` or `NoAnswerFound`).
    pub const fn is_accepted(self) -> bool {
        matches!(self, Self::Pass | Self::NoAnswerFound)
    }
}

/// Whether the candidate response asserts factual claims or explicitly abstains.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResponseKind {
    Answer,
    NoAnswerFound,
}

/// Abstention outcome aligned with the shared `no_answer_found` contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbstentionOutcome {
    GroundedAllowed,
    NoAnswerFound,
}

/// Machine-readable reason why abstention is required or declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbstentionReason {
    PackDigestInvalid,
    PackBlockerPresent,
    SourceMissing,
    SourceStale,
    SourceInvalid,
    SourceUnauthorized,
    SourceUnsupported,
    SourceOverBudget,
    FrameworkVersionIncompatible,
    FrameworkVersionUnknown,
    FrameworkDocsMissing,
    NoEvidenceItems,
    ExplicitAbstention,
}

/// Machine-readable violation codes emitted on fail-closed checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViolationCode {
    PackDigestInvalid,
    EmptyAnswer,
    UncitedClaim,
    CitationUnknownItem,
    CitationSpanMismatch,
    CitationSourceMismatch,
    CitationRevisionMismatch,
    /// A `framework_doc` citation resolved to an item outside the framework namespace.
    CitationKindMismatch,
    CitationDigestMismatch,
    ItemDigestMissing,
    ItemContentDigestMismatch,
    SourceUnauthorized,
    SourceNotAvailable,
    FrameworkVersionUnsupported,
    AbstentionRequired,
    AbstentionReasonMissing,
    AbstentionWithClaims,
}

/// Per-claim verification status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimStatus {
    Verified,
    Uncited,
    Failed,
}

/// Structured citation pointer attached to a claim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitationRef {
    /// Target `EvidenceItem.id` in `EvidencePack.items`.
    pub item_id: String,
    /// Optional span assertion; when present, must match `item.source.span`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<String>,
    /// Optional source locator/id assertion; when present, must match `item.source.id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    /// Optional pinned revision assertion; when present, must match `item.source.revision`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// Optional content digest assertion; when present, must match `item.source.sha256`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_sha256: Option<String>,
    /// Optional citation kind hint. `framework_doc` must resolve to a framework item;
    /// the other kinds are not checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<CitationKind>,
}

impl CitationRef {
    pub fn item(item_id: impl Into<String>) -> Self {
        Self {
            item_id: item_id.into(),
            span: None,
            source_id: None,
            revision: None,
            content_sha256: None,
            kind: None,
        }
    }

    pub fn with_span(mut self, span: impl Into<String>) -> Self {
        self.span = Some(span.into());
        self
    }

    pub fn with_source_id(mut self, source_id: impl Into<String>) -> Self {
        self.source_id = Some(source_id.into());
        self
    }

    pub fn with_revision(mut self, revision: impl Into<String>) -> Self {
        self.revision = Some(revision.into());
        self
    }

    pub fn with_content_sha256(mut self, sha256: impl Into<String>) -> Self {
        self.content_sha256 = Some(sha256.into());
        self
    }

    pub fn with_kind(mut self, kind: CitationKind) -> Self {
        self.kind = Some(kind);
        self
    }
}

/// One factual claim or assertion in an Ask answer, Plan step, or Execute rationale.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub citations: Vec<CitationRef>,
}

impl Claim {
    pub fn new(
        id: impl Into<String>,
        text: impl Into<String>,
        citations: Vec<CitationRef>,
    ) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            citations,
        }
    }
}

/// Explicit evidence gap declared by a response (parallel to `Gap:` in `merry-answer-check-1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceGap {
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<GraphNamespace>,
    pub message: String,
}

/// Structured response candidate submitted to the shared citation checker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredResponse {
    pub kind: ResponseKind,
    #[serde(default)]
    pub claims: Vec<Claim>,
    #[serde(default)]
    pub gaps: Vec<EvidenceGap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abstention_reason: Option<String>,
}

impl StructuredResponse {
    pub fn answer(claims: Vec<Claim>) -> Self {
        Self {
            kind: ResponseKind::Answer,
            claims,
            gaps: Vec::new(),
            abstention_reason: None,
        }
    }

    pub fn no_answer_found(reason: impl Into<String>) -> Self {
        Self {
            kind: ResponseKind::NoAnswerFound,
            claims: Vec::new(),
            gaps: Vec::new(),
            abstention_reason: Some(reason.into()),
        }
    }

    pub fn with_gaps(mut self, gaps: Vec<EvidenceGap>) -> Self {
        self.gaps = gaps;
        self
    }
}

/// Tuning options for deterministic citation verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CitationCheckOptions {
    /// When true, also recomputes SHA-256 over each cited `EvidenceItem.content` and requires it
    /// to equal `item.source.sha256`. Useful when every item carries a content-level digest.
    pub verify_item_content_sha256: bool,
}

/// Blocking evidence condition discovered on an `EvidencePack`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockingCondition {
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<GraphNamespace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<SourceStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compatibility: Option<VersionCompatibility>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub referent: Option<String>,
    pub message: String,
}

impl BlockingCondition {
    fn cmp_deterministic(&self, other: &Self) -> std::cmp::Ordering {
        self.namespace
            .cmp(&other.namespace)
            .then_with(|| self.code.cmp(&other.code))
            .then_with(|| {
                self.status
                    .map(SourceStatus::as_str)
                    .cmp(&other.status.map(SourceStatus::as_str))
            })
            .then_with(|| {
                self.compatibility
                    .map(VersionCompatibility::as_str)
                    .cmp(&other.compatibility.map(VersionCompatibility::as_str))
            })
            .then_with(|| self.referent.cmp(&other.referent))
            .then_with(|| self.message.cmp(&other.message))
    }
}

/// Deterministic abstention decision for Ask, Plan, and Execute consumers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbstentionDecision {
    pub required: bool,
    pub outcome: AbstentionOutcome,
    pub reasons: Vec<AbstentionReason>,
    pub blockers: Vec<BlockingCondition>,
    pub summary: String,
}

/// Resolution outcome for one `CitationRef`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitationResolution {
    pub item_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<GraphNamespace>,
    pub state: CitationResolutionState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<CitationKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_span: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_sha256: Option<String>,
    pub violation_codes: Vec<ViolationCode>,
}

/// Per-claim check report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimCheckResult {
    pub claim_id: String,
    pub status: ClaimStatus,
    pub citations: Vec<CitationResolution>,
    pub violation_codes: Vec<ViolationCode>,
}

/// One deterministic violation entry.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CitationViolation {
    pub code: ViolationCode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<GraphNamespace>,
    pub message: String,
}

/// Deterministic citation coverage summary (MME-9606 C5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitationCoverage {
    pub total_claims: usize,
    pub cited_claims: usize,
    pub verified_claims: usize,
    pub uncited_claims: usize,
    pub failed_claims: usize,
    pub total_citations: usize,
    pub verified_citations: usize,
    pub unverified_citations: usize,
    pub withheld_citations: usize,
    pub declared_gaps: usize,
    /// Verified claim coverage in basis points (`0..=10_000`, where `10_000` = 100.00%).
    pub verified_claim_coverage_bps: u32,
}

/// Full deterministic report returned by `verify_citations`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitationCheckReport {
    pub contract: String,
    pub shared_contract_compat: String,
    pub mode: EvidenceMode,
    pub pack_sha256: String,
    pub pack_digest_valid: bool,
    pub verdict: CheckVerdict,
    pub abstention: AbstentionDecision,
    pub coverage: CitationCoverage,
    pub claims: Vec<ClaimCheckResult>,
    pub gaps: Vec<EvidenceGap>,
    pub blockers: Vec<BlockingCondition>,
    pub violations: Vec<CitationViolation>,
}

fn canonicalize_json(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut sorted: BTreeMap<&String, Value> = BTreeMap::new();
            for (k, val) in map {
                sorted.insert(k, canonicalize_json(val));
            }
            let mut out = Map::new();
            for (k, val) in sorted {
                out.insert(k.clone(), val);
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(canonicalize_json).collect()),
        other => other.clone(),
    }
}

impl CitationCheckReport {
    /// Returns true when the response was accepted (`Pass` or `NoAnswerFound`).
    pub const fn is_accepted(&self) -> bool {
        self.verdict.is_accepted()
    }

    /// Serializes the report to canonical JSON with deterministic key order.
    pub fn to_canonical_json(&self) -> Result<String, String> {
        let val = serde_json::to_value(self)
            .map_err(|e| format!("CITATION_CHECK_SERIALIZE_ERROR: {e}"))?;
        serde_json::to_string(&canonicalize_json(&val))
            .map_err(|e| format!("CITATION_CHECK_SERIALIZE_ERROR: {e}"))
    }
}

fn status_to_abstention_reason(status: SourceStatus) -> Option<AbstentionReason> {
    match status {
        SourceStatus::Available | SourceStatus::NotApplicable => None,
        SourceStatus::Missing => Some(AbstentionReason::SourceMissing),
        SourceStatus::Stale => Some(AbstentionReason::SourceStale),
        SourceStatus::Invalid => Some(AbstentionReason::SourceInvalid),
        SourceStatus::Unauthorized => Some(AbstentionReason::SourceUnauthorized),
        SourceStatus::Unsupported => Some(AbstentionReason::SourceUnsupported),
        SourceStatus::OverBudget => Some(AbstentionReason::SourceOverBudget),
    }
}

fn compatibility_to_abstention_reason(compat: VersionCompatibility) -> Option<AbstentionReason> {
    match compat {
        VersionCompatibility::Supported => None,
        VersionCompatibility::Incompatible => Some(AbstentionReason::FrameworkVersionIncompatible),
        VersionCompatibility::Unknown => Some(AbstentionReason::FrameworkVersionUnknown),
        VersionCompatibility::MissingDocs => Some(AbstentionReason::FrameworkDocsMissing),
    }
}

fn namespace_status(pack: &EvidencePack, ns: GraphNamespace) -> SourceStatus {
    match ns {
        GraphNamespace::Framework => pack.sources.framework.status,
        GraphNamespace::Application => pack.sources.application.status,
        GraphNamespace::Work => pack.sources.work.status,
        // The first registered graph that is not available, else available.
        GraphNamespace::Registered => pack
            .sources
            .registered
            .iter()
            .map(|graph| graph.status)
            .find(|status| *status != SourceStatus::Available)
            .unwrap_or(SourceStatus::Available),
    }
}

/// The status of the graph `item` came from. An item of a registered graph that the pack does
/// not list is `missing`.
fn item_status(pack: &EvidencePack, item: &EvidenceItem) -> SourceStatus {
    match item.namespace {
        GraphNamespace::Registered => pack
            .sources
            .status_of(item.graph())
            .unwrap_or(SourceStatus::Missing),
        ns => namespace_status(pack, ns),
    }
}

fn collect_pack_blockers(pack: &EvidencePack) -> (Vec<AbstentionReason>, Vec<BlockingCondition>) {
    let mut reasons = Vec::new();
    let mut blockers = Vec::new();

    for b in &pack.blockers {
        reasons.push(AbstentionReason::PackBlockerPresent);
        if let Some(r) = status_to_abstention_reason(b.status) {
            reasons.push(r);
        }
        blockers.push(BlockingCondition {
            code: b.code.clone(),
            namespace: Some(b.namespace),
            status: Some(b.status),
            compatibility: None,
            referent: b.referent.clone(),
            message: b.message.clone(),
        });
    }

    for ns in [
        GraphNamespace::Framework,
        GraphNamespace::Application,
        GraphNamespace::Work,
    ] {
        let status = namespace_status(pack, ns);
        if let Some(reason) = status_to_abstention_reason(status) {
            reasons.push(reason);
            blockers.push(BlockingCondition {
                code: format!(
                    "SOURCE_{}_{}",
                    ns.as_str().to_ascii_uppercase(),
                    status.as_str().to_ascii_uppercase()
                ),
                namespace: Some(ns),
                status: Some(status),
                compatibility: None,
                referent: None,
                message: format!(
                    "Graph namespace '{}' has blocking status '{}'.",
                    ns.as_str(),
                    status.as_str()
                ),
            });
        }
    }

    if pack.sources.framework.status != SourceStatus::NotApplicable {
        let compat = pack.sources.framework.compatibility;
        if let Some(reason) = compatibility_to_abstention_reason(compat) {
            reasons.push(reason);
            blockers.push(BlockingCondition {
                code: format!(
                    "FRAMEWORK_COMPATIBILITY_{}",
                    compat.as_str().to_ascii_uppercase()
                ),
                namespace: Some(GraphNamespace::Framework),
                status: Some(pack.sources.framework.status),
                compatibility: Some(compat),
                referent: pack.sources.framework.package_version.clone(),
                message: format!(
                    "Framework docs compatibility is '{}' (installed version: {}).",
                    compat.as_str(),
                    pack.sources
                        .framework
                        .package_version
                        .as_deref()
                        .unwrap_or("unknown")
                ),
            });
        }
    }

    if pack.items.is_empty() {
        reasons.push(AbstentionReason::NoEvidenceItems);
        blockers.push(BlockingCondition {
            code: "NO_EVIDENCE_ITEMS".to_string(),
            namespace: None,
            status: None,
            compatibility: None,
            referent: None,
            message: "Evidence pack contains zero items; grounded answering is not possible."
                .to_string(),
        });
    }

    reasons.sort();
    reasons.dedup();
    blockers.sort_by(BlockingCondition::cmp_deterministic);
    blockers.dedup();
    (reasons, blockers)
}

/// Evaluates whether an `EvidencePack` requires abstention (`no_answer_found`) before or during
/// response verification.
pub fn evaluate_abstention(pack: &EvidencePack) -> Result<AbstentionDecision, String> {
    let digest_ok = pack.verify_digest()?;
    if !digest_ok {
        let blocker = BlockingCondition {
            code: "PACK_DIGEST_INVALID".to_string(),
            namespace: None,
            status: Some(SourceStatus::Invalid),
            compatibility: None,
            referent: Some(pack.pack_sha256.clone()),
            message: "Evidence pack digest verification failed; pack may have been tampered with."
                .to_string(),
        };
        return Ok(AbstentionDecision {
            required: true,
            outcome: AbstentionOutcome::NoAnswerFound,
            reasons: vec![AbstentionReason::PackDigestInvalid],
            blockers: vec![blocker],
            summary: "Abstention required: evidence pack digest is invalid.".to_string(),
        });
    }

    let (reasons, blockers) = collect_pack_blockers(pack);
    if !reasons.is_empty() {
        let summary = format!(
            "Abstention required (no_answer_found): {} blocking condition(s) present.",
            blockers.len()
        );
        return Ok(AbstentionDecision {
            required: true,
            outcome: AbstentionOutcome::NoAnswerFound,
            reasons,
            blockers,
            summary,
        });
    }

    Ok(AbstentionDecision {
        required: false,
        outcome: AbstentionOutcome::GroundedAllowed,
        reasons: Vec::new(),
        blockers: Vec::new(),
        summary: "Evidence pack verified and available for grounded claims.".to_string(),
    })
}

/// Verifies a structured response against a frozen `EvidencePack` using default options.
pub fn verify_citations(
    pack: &EvidencePack,
    response: &StructuredResponse,
) -> Result<CitationCheckReport, String> {
    verify_citations_with_options(pack, response, &CitationCheckOptions::default())
}

/// Verifies a structured response against a frozen `EvidencePack` with explicit options.
pub fn verify_citations_with_options(
    pack: &EvidencePack,
    response: &StructuredResponse,
    options: &CitationCheckOptions,
) -> Result<CitationCheckReport, String> {
    let pack_digest_valid = pack.verify_digest()?;
    let mut abstention = evaluate_abstention(pack)?;

    let mut gaps = response.gaps.clone();
    gaps.sort_by(|a, b| {
        (a.namespace, a.code.as_str(), a.message.as_str()).cmp(&(
            b.namespace,
            b.code.as_str(),
            b.message.as_str(),
        ))
    });

    if !pack_digest_valid {
        let violation = CitationViolation {
            code: ViolationCode::PackDigestInvalid,
            claim_id: None,
            item_id: None,
            namespace: None,
            message: format!(
                "EvidencePack digest verification failed for schema '{}' (pack_sha256='{}').",
                pack.schema, pack.pack_sha256
            ),
        };
        let blockers = abstention.blockers.clone();
        return Ok(CitationCheckReport {
            contract: CITATION_CHECK_CONTRACT.to_string(),
            shared_contract_compat: SHARED_ANSWER_CHECK_COMPAT.to_string(),
            mode: pack.mode,
            pack_sha256: pack.pack_sha256.clone(),
            pack_digest_valid: false,
            verdict: CheckVerdict::Fail,
            abstention,
            coverage: CitationCoverage {
                total_claims: response.claims.len(),
                cited_claims: 0,
                verified_claims: 0,
                uncited_claims: 0,
                failed_claims: response.claims.len(),
                total_citations: response.claims.iter().map(|c| c.citations.len()).sum(),
                verified_citations: 0,
                unverified_citations: response.claims.iter().map(|c| c.citations.len()).sum(),
                withheld_citations: 0,
                declared_gaps: gaps.len(),
                verified_claim_coverage_bps: 0,
            },
            claims: Vec::new(),
            gaps,
            blockers,
            violations: vec![violation],
        });
    }

    let mut violations: Vec<CitationViolation> = Vec::new();
    let mut claim_results: Vec<ClaimCheckResult> = Vec::new();

    let mut cited_claims = 0usize;
    let mut verified_claims = 0usize;
    let mut uncited_claims = 0usize;
    let mut failed_claims = 0usize;
    let mut total_citations = 0usize;
    let mut verified_citations = 0usize;
    let mut unverified_citations = 0usize;
    let mut withheld_citations = 0usize;

    match response.kind {
        ResponseKind::NoAnswerFound => {
            if response
                .abstention_reason
                .as_deref()
                .map(str::trim)
                .is_none_or(str::is_empty)
            {
                violations.push(CitationViolation {
                    code: ViolationCode::AbstentionReasonMissing,
                    claim_id: None,
                    item_id: None,
                    namespace: None,
                    message:
                        "Explicit no_answer_found response must provide a non-empty abstention_reason."
                            .to_string(),
                });
            }
            if !response.claims.is_empty() {
                violations.push(CitationViolation {
                    code: ViolationCode::AbstentionWithClaims,
                    claim_id: None,
                    item_id: None,
                    namespace: None,
                    message: format!(
                        "Explicit no_answer_found response must not include factual claims (found {}).",
                        response.claims.len()
                    ),
                });
                failed_claims = response.claims.len();
            }

            if !abstention.required && violations.is_empty() {
                abstention.outcome = AbstentionOutcome::NoAnswerFound;
                abstention
                    .reasons
                    .push(AbstentionReason::ExplicitAbstention);
                abstention.reasons.sort();
                abstention.reasons.dedup();
                abstention.summary = response
                    .abstention_reason
                    .clone()
                    .unwrap_or_else(|| "Explicit no_answer_found abstention.".to_string());
            }

            violations.sort();
            let verdict = if violations.is_empty() {
                CheckVerdict::NoAnswerFound
            } else {
                CheckVerdict::Fail
            };
            let blockers = abstention.blockers.clone();
            return Ok(CitationCheckReport {
                contract: CITATION_CHECK_CONTRACT.to_string(),
                shared_contract_compat: SHARED_ANSWER_CHECK_COMPAT.to_string(),
                mode: pack.mode,
                pack_sha256: pack.pack_sha256.clone(),
                pack_digest_valid: true,
                verdict,
                abstention,
                coverage: CitationCoverage {
                    total_claims: response.claims.len(),
                    cited_claims: 0,
                    verified_claims: 0,
                    uncited_claims: 0,
                    failed_claims,
                    total_citations: 0,
                    verified_citations: 0,
                    unverified_citations: 0,
                    withheld_citations: 0,
                    declared_gaps: gaps.len(),
                    verified_claim_coverage_bps: 0,
                },
                claims: Vec::new(),
                gaps,
                blockers,
                violations,
            });
        }
        ResponseKind::Answer => {
            if abstention.required {
                violations.push(CitationViolation {
                    code: ViolationCode::AbstentionRequired,
                    claim_id: None,
                    item_id: None,
                    namespace: None,
                    message: format!(
                        "Grounded answer rejected because evidence pack requires abstention (no_answer_found): {}",
                        abstention.summary
                    ),
                });
            }

            if response.claims.is_empty() {
                violations.push(CitationViolation {
                    code: ViolationCode::EmptyAnswer,
                    claim_id: None,
                    item_id: None,
                    namespace: None,
                    message: "Answer response must contain at least one cited claim or explicitly abstain with no_answer_found.".to_string(),
                });
            }

            let items_by_id: HashMap<&str, &EvidenceItem> = pack
                .items
                .iter()
                .map(|item| (item.id.as_str(), item))
                .collect();

            for claim in &response.claims {
                if claim.citations.is_empty() {
                    uncited_claims += 1;
                    failed_claims += 1;
                    violations.push(CitationViolation {
                        code: ViolationCode::UncitedClaim,
                        claim_id: Some(claim.id.clone()),
                        item_id: None,
                        namespace: None,
                        message: format!(
                            "Claim '{}' has no citations; uncited factual claims are rejected.",
                            claim.id
                        ),
                    });
                    claim_results.push(ClaimCheckResult {
                        claim_id: claim.id.clone(),
                        status: ClaimStatus::Uncited,
                        citations: Vec::new(),
                        violation_codes: vec![ViolationCode::UncitedClaim],
                    });
                    continue;
                }

                cited_claims += 1;
                let mut claim_violation_codes: Vec<ViolationCode> = Vec::new();
                let mut resolutions: Vec<CitationResolution> = Vec::new();

                for citation in &claim.citations {
                    total_citations += 1;
                    let (resolution, cit_violations) =
                        verify_single_citation(pack, &items_by_id, &claim.id, citation, options);

                    match resolution.state {
                        CitationResolutionState::Verified => verified_citations += 1,
                        CitationResolutionState::Unverified => unverified_citations += 1,
                        CitationResolutionState::Withheld => withheld_citations += 1,
                    }

                    claim_violation_codes.extend(resolution.violation_codes.iter().copied());
                    violations.extend(cit_violations);
                    resolutions.push(resolution);
                }

                claim_violation_codes.sort();
                claim_violation_codes.dedup();

                let status = if claim_violation_codes.is_empty() {
                    verified_claims += 1;
                    ClaimStatus::Verified
                } else {
                    failed_claims += 1;
                    ClaimStatus::Failed
                };

                claim_results.push(ClaimCheckResult {
                    claim_id: claim.id.clone(),
                    status,
                    citations: resolutions,
                    violation_codes: claim_violation_codes,
                });
            }
        }
    }

    violations.sort();
    let total_claims = response.claims.len();
    let verified_claim_coverage_bps = if total_claims == 0 {
        0
    } else {
        ((verified_claims as u64) * 10_000 / (total_claims as u64)) as u32
    };

    let verdict = if violations.is_empty() {
        CheckVerdict::Pass
    } else {
        CheckVerdict::Fail
    };

    let blockers = abstention.blockers.clone();

    Ok(CitationCheckReport {
        contract: CITATION_CHECK_CONTRACT.to_string(),
        shared_contract_compat: SHARED_ANSWER_CHECK_COMPAT.to_string(),
        mode: pack.mode,
        pack_sha256: pack.pack_sha256.clone(),
        pack_digest_valid: true,
        verdict,
        abstention,
        coverage: CitationCoverage {
            total_claims,
            cited_claims,
            verified_claims,
            uncited_claims,
            failed_claims,
            total_citations,
            verified_citations,
            unverified_citations,
            withheld_citations,
            declared_gaps: gaps.len(),
            verified_claim_coverage_bps,
        },
        claims: claim_results,
        gaps,
        blockers,
        violations,
    })
}

fn verify_single_citation(
    pack: &EvidencePack,
    items_by_id: &HashMap<&str, &EvidenceItem>,
    claim_id: &str,
    citation: &CitationRef,
    options: &CitationCheckOptions,
) -> (CitationResolution, Vec<CitationViolation>) {
    let mut cit_violations = Vec::new();
    let mut codes = Vec::new();

    let Some(item) = items_by_id.get(citation.item_id.as_str()).copied() else {
        codes.push(ViolationCode::CitationUnknownItem);
        cit_violations.push(CitationViolation {
            code: ViolationCode::CitationUnknownItem,
            claim_id: Some(claim_id.to_string()),
            item_id: Some(citation.item_id.clone()),
            namespace: None,
            message: format!(
                "Claim '{claim_id}' cites unknown evidence item '{}' not present in pack.",
                citation.item_id
            ),
        });
        return (
            CitationResolution {
                item_id: citation.item_id.clone(),
                namespace: None,
                state: CitationResolutionState::Unverified,
                kind: citation.kind,
                matched_span: None,
                matched_revision: None,
                matched_sha256: None,
                violation_codes: codes,
            },
            cit_violations,
        );
    };

    let ns = item.namespace;
    let mut withheld = false;

    // 1. Verify source graph availability (fail closed on anything other than Available).
    let status = item_status(pack, item);
    if status == SourceStatus::Unauthorized {
        withheld = true;
        codes.push(ViolationCode::SourceUnauthorized);
        cit_violations.push(CitationViolation {
            code: ViolationCode::SourceUnauthorized,
            claim_id: Some(claim_id.to_string()),
            item_id: Some(item.id.clone()),
            namespace: Some(ns),
            message: format!(
                "Claim '{claim_id}' cites '{}' from unauthorized namespace '{}'.",
                item.id,
                ns.as_str()
            ),
        });
    } else if status != SourceStatus::Available {
        codes.push(ViolationCode::SourceNotAvailable);
        cit_violations.push(CitationViolation {
            code: ViolationCode::SourceNotAvailable,
            claim_id: Some(claim_id.to_string()),
            item_id: Some(item.id.clone()),
            namespace: Some(ns),
            message: format!(
                "Claim '{claim_id}' cites '{}' from namespace '{}' with status '{}' (requires 'available').",
                item.id,
                ns.as_str(),
                status.as_str()
            ),
        });
    }

    // 2. Verify framework version compatibility (must be Supported for framework citations).
    if ns == GraphNamespace::Framework
        && pack.sources.framework.compatibility != VersionCompatibility::Supported
    {
        codes.push(ViolationCode::FrameworkVersionUnsupported);
        cit_violations.push(CitationViolation {
            code: ViolationCode::FrameworkVersionUnsupported,
            claim_id: Some(claim_id.to_string()),
            item_id: Some(item.id.clone()),
            namespace: Some(ns),
            message: format!(
                "Claim '{claim_id}' cites framework item '{}' under compatibility '{}' (requires 'supported').",
                item.id,
                pack.sources.framework.compatibility.as_str()
            ),
        });
    }

    // 3. Verify span / source_id / revision assertions when provided.
    if let Some(expected_span) = citation.span.as_deref()
        && (expected_span.trim().is_empty() || expected_span != item.source.span)
    {
        codes.push(ViolationCode::CitationSpanMismatch);
        cit_violations.push(CitationViolation {
            code: ViolationCode::CitationSpanMismatch,
            claim_id: Some(claim_id.to_string()),
            item_id: Some(item.id.clone()),
            namespace: Some(ns),
            message: format!(
                "Claim '{claim_id}' cited span '{expected_span}' for '{}', but pack item has span '{}'.",
                item.id, item.source.span
            ),
        });
    }

    if let Some(expected_source_id) = citation.source_id.as_deref()
        && (expected_source_id.trim().is_empty() || expected_source_id != item.source.id)
    {
        codes.push(ViolationCode::CitationSourceMismatch);
        cit_violations.push(CitationViolation {
            code: ViolationCode::CitationSourceMismatch,
            claim_id: Some(claim_id.to_string()),
            item_id: Some(item.id.clone()),
            namespace: Some(ns),
            message: format!(
                "Claim '{claim_id}' cited source_id '{expected_source_id}' for '{}', but pack item has source_id '{}'.",
                item.id, item.source.id
            ),
        });
    }

    if let Some(expected_rev) = citation.revision.as_deref()
        && (expected_rev.trim().is_empty() || expected_rev != item.source.revision)
    {
        codes.push(ViolationCode::CitationRevisionMismatch);
        cit_violations.push(CitationViolation {
            code: ViolationCode::CitationRevisionMismatch,
            claim_id: Some(claim_id.to_string()),
            item_id: Some(item.id.clone()),
            namespace: Some(ns),
            message: format!(
                "Claim '{claim_id}' cited revision '{expected_rev}' for '{}', but pack item has revision '{}'.",
                item.id, item.source.revision
            ),
        });
    }

    // A framework_doc citation claims framework documentation. Application or work text
    // never stands in for it, even when the pointer resolves (MME-9974).
    if citation.kind == Some(CitationKind::FrameworkDoc) && ns != GraphNamespace::Framework {
        codes.push(ViolationCode::CitationKindMismatch);
        cit_violations.push(CitationViolation {
            code: ViolationCode::CitationKindMismatch,
            claim_id: Some(claim_id.to_string()),
            item_id: Some(item.id.clone()),
            namespace: Some(ns),
            message: format!(
                "Claim '{claim_id}' cites '{}' as framework documentation, but the item is from namespace '{}'.",
                item.id,
                ns.as_str()
            ),
        });
    }

    // 4. Verify item digest presence, citation content_sha256 match, and optional content recomputation.
    if item.source.sha256.trim().is_empty() {
        codes.push(ViolationCode::ItemDigestMissing);
        cit_violations.push(CitationViolation {
            code: ViolationCode::ItemDigestMissing,
            claim_id: Some(claim_id.to_string()),
            item_id: Some(item.id.clone()),
            namespace: Some(ns),
            message: format!(
                "Evidence item '{}' in pack has an empty source.sha256 digest.",
                item.id
            ),
        });
    } else if let Some(expected_sha) = citation.content_sha256.as_deref()
        && expected_sha != item.source.sha256
    {
        codes.push(ViolationCode::CitationDigestMismatch);
        cit_violations.push(CitationViolation {
            code: ViolationCode::CitationDigestMismatch,
            claim_id: Some(claim_id.to_string()),
            item_id: Some(item.id.clone()),
            namespace: Some(ns),
            message: format!(
                "Claim '{claim_id}' cited content_sha256 '{expected_sha}' for '{}', but pack item has '{}'.",
                item.id, item.source.sha256
            ),
        });
    }

    if options.verify_item_content_sha256 && !item.source.sha256.trim().is_empty() {
        let actual_sha = content_sha256(&item.content);
        if actual_sha != item.source.sha256 {
            codes.push(ViolationCode::ItemContentDigestMismatch);
            cit_violations.push(CitationViolation {
                code: ViolationCode::ItemContentDigestMismatch,
                claim_id: Some(claim_id.to_string()),
                item_id: Some(item.id.clone()),
                namespace: Some(ns),
                message: format!(
                    "Evidence item '{}' content SHA-256 '{actual_sha}' does not match stored source.sha256 '{}'.",
                    item.id, item.source.sha256
                ),
            });
        }
    }

    codes.sort();
    codes.dedup();

    let state = if codes.is_empty() {
        CitationResolutionState::Verified
    } else if withheld {
        CitationResolutionState::Withheld
    } else {
        CitationResolutionState::Unverified
    };

    (
        CitationResolution {
            item_id: item.id.clone(),
            namespace: Some(ns),
            state,
            kind: citation.kind,
            matched_span: Some(item.source.span.clone()),
            matched_revision: Some(item.source.revision.clone()),
            matched_sha256: Some(item.source.sha256.clone()),
            violation_codes: codes,
        },
        cit_violations,
    )
}
