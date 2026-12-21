//! Molly's router (lifecycle stage 9). It reads `handoff.json`, the routing config, the Tarpit
//! baseline and the attempt history, applies the rules of `contracts/wave0/README.md`
//! "Routing rules" top down, and returns the `route.json` document. It calls no model and uses
//! no network; the only inputs are the values handed to [`route`].

pub mod config;
mod glob;
pub mod handoff;
mod rules;
mod time;
pub mod vocab;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub use config::Config;
pub use vocab::Tier;

/// One earlier attempt, as the budget ledger (R6) records it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Previous {
    pub attempt: u32,
    pub run_id: String,
    pub tier: Tier,
    pub outcome: String,
    pub fingerprint: Option<Fingerprint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fingerprint {
    pub digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<Value>,
}

/// This attempt's number (counted across runs of the task) and the attempts before it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attempts {
    pub number: u32,
    pub previous: Vec<Previous>,
}

impl Attempts {
    /// The first attempt: nothing before it.
    pub fn first() -> Attempts {
        Attempts {
            number: 1,
            previous: Vec::new(),
        }
    }
}

/// The Tarpit baseline result (R4, stage 8).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Baseline {
    pub status: String,
    pub receipt_sha256: Option<String>,
    pub accidental: Vec<Finding>,
}

/// One Tarpit finding, field for field as `common.schema.json` `tarpit_finding`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub code: String,
    pub classification: String,
    pub severity: String,
    pub path: String,
    pub line: u64,
    pub problem: String,
    pub recommendation: String,
}

impl Finding {
    fn valid(&self) -> bool {
        matches!(self.code.as_str(), "A" | "B" | "C" | "D" | "E" | "F" | "G")
            && matches!(
                self.classification.as_str(),
                "essential" | "accidental" | "pragmatic"
            )
            && matches!(self.severity.as_str(), "blocking" | "warning")
            && vocab::repo_path(&self.path)
            && !self.problem.is_empty()
            && !self.recommendation.is_empty()
    }
}

impl Baseline {
    /// R4 wrote nothing.
    pub fn missing() -> Baseline {
        Baseline {
            status: "missing".into(),
            receipt_sha256: None,
            accidental: Vec::new(),
        }
    }

    pub(crate) fn findings_valid(&self) -> bool {
        self.accidental.iter().all(Finding::valid)
    }

    /// The `inputs.tarpit_baseline` path that makes the baseline unusable, or `None`.
    /// `clean` with a finding, or `accidental_found` with none, contradict themselves.
    pub(crate) fn problem(&self) -> Option<&'static str> {
        const BASE: &str = "inputs.tarpit_baseline";
        match self.status.as_str() {
            "clean" | "accidental_found" => {}
            "missing" => return Some("inputs.tarpit_baseline.receipt_sha256"),
            _ => return Some("inputs.tarpit_baseline.status"),
        }
        if !self.receipt_sha256.as_deref().is_some_and(vocab::sha256) {
            return Some("inputs.tarpit_baseline.receipt_sha256");
        }
        if !self.findings_valid() {
            return Some("inputs.tarpit_baseline.accidental");
        }
        if (self.status == "clean") == !self.accidental.is_empty() {
            return Some(BASE);
        }
        None
    }
}

/// Everything [`route`] reads. `handoff_bytes` and `config_bytes` are the files as stored, so
/// the recorded SHA-256 is the one of the file a reader opens.
pub struct Request<'a> {
    pub handoff_bytes: &'a [u8],
    pub config_bytes: &'a [u8],
    pub baseline: Baseline,
    pub attempts: Attempts,
    /// RFC 3339 UTC time written to `routed_at`; the current time when `None`.
    pub routed_at: Option<String>,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut out, byte| {
            out.push_str(&format!("{byte:02x}"));
            out
        })
}

/// Produce the `route.json` document, a routed decision or a refusal. An `Err` means there is
/// nothing to write: the config or the hand-off could not be read at all.
pub fn route(request: &Request) -> Result<Value, String> {
    let config = Config::parse(
        std::str::from_utf8(request.config_bytes).map_err(|e| format!("routing config: {e}"))?,
    )?;
    let doc: Value =
        serde_json::from_slice(request.handoff_bytes).map_err(|e| format!("handoff.json: {e}"))?;
    let handoff = handoff::read(&doc)?;
    let attempts = &request.attempts;
    if attempts.number < 1 {
        return Err("attempt number must be at least 1".into());
    }
    if attempts.previous.len() as u64 + 1 != u64::from(attempts.number) {
        return Err(format!(
            "attempt history: attempt {} needs {} previous attempts, got {}",
            attempts.number,
            attempts.number - 1,
            attempts.previous.len()
        ));
    }
    for (index, previous) in attempts.previous.iter().enumerate() {
        if previous.attempt as usize != index + 1 {
            return Err(format!(
                "attempt history: entry {} is attempt {}; previous attempts must be 1..{} once each, in order",
                index + 1,
                previous.attempt,
                attempts.number - 1
            ));
        }
        if !matches!(
            previous.outcome.as_str(),
            "PASS" | "FAIL" | "REVIEW_REQUIRED" | "NOT_RUN"
        ) {
            return Err(format!(
                "attempt {}: unknown outcome {:?}",
                previous.attempt, previous.outcome
            ));
        }
        if previous.run_id.is_empty()
            || previous.run_id.len() > 100
            || !previous
                .run_id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(format!(
                "attempt {}: run_id is not a run id",
                previous.attempt
            ));
        }
        if let Some(fingerprint) = &previous.fingerprint
            && !vocab::sha256(&fingerprint.digest)
        {
            return Err(format!(
                "attempt {}: fingerprint digest is not a SHA-256",
                previous.attempt
            ));
        }
    }
    if let Some(at) = &request.routed_at
        && !time::valid_rfc3339(at)
    {
        return Err(format!(
            "routed_at {at:?} is not an RFC 3339 UTC or offset time"
        ));
    }

    let facts = rules::Facts::gather(&handoff, &config, &request.baseline, attempts);
    let decision = rules::decide(&facts, &handoff, &config, attempts);

    let routed_at = request.routed_at.clone().unwrap_or_else(time::now_utc);
    Ok(json!({
        "schema_version": "route.v1",
        "handoff_id": handoff.id,
        "handoff_sha256": sha256_hex(request.handoff_bytes),
        "routing_config_sha256": sha256_hex(request.config_bytes),
        "routed_at": routed_at,
        "lifecycle_stage": "route",
        "attempt": serde_json::to_value(attempts).map_err(|e| e.to_string())?,
        "inputs": facts.to_json(&request.baseline),
        "decision": decision,
    }))
}
