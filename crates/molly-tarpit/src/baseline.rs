//! Lifecycle stage 8, `tarpit-baseline`: review each target file as it is now, before any code is
//! written. One request per file, so each review is cached by that file's bytes and reused by
//! every later change to the same bytes. The receipt feeds the router (`route.json`
//! `inputs.tarpit_baseline`) and the delta review.
//!
//! Accidental complexity found here is a question for a person (simplify first, or port as-is);
//! this module only reports it.

use std::path::Path;

use molly_complexity::structure::{ProbeResult, compare};
use serde_json::{Value, json};

use crate::Finding;
use crate::input::Files;
use crate::observations;
use crate::receipt;
use crate::review::{Review, ReviewError, Reviewer};

pub const SCHEMA_VERSION: &str = "tarpit-baseline.v1";

/// The task text of every baseline review. It names no ticket, so the review of a file's bytes
/// is the same for every change and the cache can reuse it.
pub const BASELINE_TASK: &str = "Baseline review before any change is written. The before and after files are the same bytes. Report the complexity already in them, so a later review of the change can tell what the change added.";

/// What every Tarpit document says about itself.
pub const NOTE: &str = "A Tarpit review is advice for a person and the router. It is not a verification result: it passes, approves and verifies nothing.";

/// The router's reading of a baseline (`route.schema.json` `tarpit_baseline.status`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BaselineStatus {
    /// Every target file was reviewed and none has accidental complexity.
    Clean,
    /// Every target file was reviewed and at least one finding is accidental.
    AccidentalFound,
    /// A file could not be reviewed. The router reads this as `missing`.
    Incomplete,
}

impl BaselineStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            BaselineStatus::Clean => "clean",
            BaselineStatus::AccidentalFound => "accidental_found",
            BaselineStatus::Incomplete => "incomplete",
        }
    }

    /// The value `route.json` takes: `incomplete` is `missing` there.
    pub fn route_status(self) -> &'static str {
        match self {
            BaselineStatus::Incomplete => "missing",
            other => other.as_str(),
        }
    }
}

/// One target file's baseline.
#[derive(Clone, Debug)]
pub struct BaselineFile {
    pub path: String,
    pub sha256: String,
    pub bytes: Vec<u8>,
    pub structure: ProbeResult,
    pub review: Result<Review, ReviewError>,
}

#[derive(Clone, Debug)]
pub struct BaselineReceipt {
    pub model: String,
    pub tier: &'static str,
    pub provider: &'static str,
    pub files: Vec<BaselineFile>,
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

/// Review each target file as it is now.
pub fn baseline(reviewer: &Reviewer<'_>, files: &[(String, Vec<u8>)]) -> BaselineReceipt {
    let mut reviewed = Vec::new();
    for (path, bytes) in files {
        let side: Files = vec![(path.clone(), Some(bytes.clone()))];
        let snapshot = observations::snapshot(&side);
        let structure = compare(&snapshot, &snapshot);
        let packet = observations::from(&structure, &side, &side);
        let review = reviewer.review(BASELINE_TASK, &side, &side, Some(packet));
        reviewed.push(BaselineFile {
            path: path.clone(),
            sha256: sha256(bytes),
            bytes: bytes.clone(),
            structure,
            review,
        });
    }

    BaselineReceipt {
        model: reviewer.model.clone(),
        tier: reviewer.tier.as_str(),
        provider: reviewer.provider.kind().as_str(),
        files: reviewed,
    }
}

impl BaselineReceipt {
    pub fn status(&self) -> BaselineStatus {
        if self.files.is_empty() || self.files.iter().any(|file| file.review.is_err()) {
            BaselineStatus::Incomplete
        } else if self.accidental().is_empty() {
            BaselineStatus::Clean
        } else {
            BaselineStatus::AccidentalFound
        }
    }

    /// Every accidental finding, in file order.
    pub fn accidental(&self) -> Vec<Finding> {
        self.findings()
            .into_iter()
            .filter(Finding::is_accidental)
            .collect()
    }

    /// Every finding of every reviewed file.
    pub fn findings(&self) -> Vec<Finding> {
        self.files
            .iter()
            .filter_map(|file| file.review.as_ref().ok())
            .flat_map(|review| review.findings.iter().cloned())
            .collect()
    }

    /// The file's baseline bytes, when its review succeeded.
    pub fn reviewed(&self, path: &str) -> Option<(&BaselineFile, &Review)> {
        self.files
            .iter()
            .find(|file| file.path == path)
            .and_then(|file| file.review.as_ref().ok().map(|review| (file, review)))
    }

    pub fn to_value(&self) -> Value {
        let files: Vec<Value> = self
            .files
            .iter()
            .map(|file| {
                let (review, error, cache_key, cached) = match &file.review {
                    Ok(review) => (
                        review.to_value(),
                        Value::Null,
                        json!(review.cache_key),
                        json!(review.cached),
                    ),
                    Err(error) => (
                        Value::Null,
                        json!(error.to_string()),
                        Value::Null,
                        Value::Null,
                    ),
                };
                json!({
                    "path": file.path,
                    "sha256": file.sha256,
                    "structure": {
                        "status": file.structure.status.as_str(),
                        "headline": file.structure.headline,
                    },
                    "cache_key": cache_key,
                    "cached": cached,
                    "review": review,
                    "error": error,
                })
            })
            .collect();

        json!({
            "schema_version": SCHEMA_VERSION,
            "stage": "tarpit-baseline",
            "note": NOTE,
            "model": self.model,
            "tier": self.tier,
            "provider": self.provider,
            "status": self.status().as_str(),
            "files": files,
            "accidental": self.accidental().iter().map(Finding::to_value).collect::<Vec<_>>(),
        })
    }

    /// Write the receipt and return the SHA-256 of its bytes.
    pub fn write(&self, path: &Path) -> std::io::Result<String> {
        receipt::write(path, &self.to_value())
    }

    /// `route.json` `inputs.tarpit_baseline`, given the SHA-256 [`BaselineReceipt::write`]
    /// returned. An incomplete baseline, or one with no written receipt (no SHA-256, or not a
    /// SHA-256), is `missing` with no receipt and no findings, so the router refuses and asks a
    /// person. `clean` and `accidental_found` always quote a receipt.
    pub fn route_input(&self, receipt_sha256: Option<&str>) -> Value {
        let status = self.status();
        let receipt = receipt_sha256.filter(|sha| {
            sha.len() == 64
                && sha
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        });
        let (Some(receipt), false) = (receipt, status == BaselineStatus::Incomplete) else {
            return json!({"status": "missing", "receipt_sha256": null, "accidental": []});
        };
        let accidental: Vec<Value> = self
            .accidental()
            .iter()
            .map(Finding::contract_value)
            .collect();
        json!({
            "status": status.route_status(),
            "receipt_sha256": receipt,
            "accidental": accidental,
        })
    }

    /// Write the receipt and return `route.json`'s input quoting it.
    pub fn write_route_input(&self, path: &Path) -> std::io::Result<Value> {
        let sha = self.write(path)?;
        Ok(self.route_input(Some(&sha)))
    }
}
