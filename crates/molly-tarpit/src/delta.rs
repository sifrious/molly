//! Lifecycle stage 12, critique: review the change itself, then compare its findings with the
//! stage 8 baseline so only complexity the change added is reported as new.
//!
//! A delta finding is **carried** only when all of these hold:
//!
//! - the file's before bytes are the bytes the baseline reviewed;
//! - the finding's after line is an unchanged line, and a line diff (longest common subsequence
//!   of whole lines) maps it to the line of a baseline finding of that file;
//! - that baseline finding has the same check code and classification, and the severity did not
//!   rise (warning to blocking);
//! - no other delta finding already carried that baseline finding.
//!
//! Everything else is **new**: findings on added, edited or moved lines, on a line with the same
//! text somewhere else, or with a raised severity. When a file is too large to diff (more than
//! `MAX_DIFF_CELLS` line pairs left after the common start and end), its changed middle maps
//! nothing, so findings there are new.
//!
//! New accidental complexity is a reason to send a simplification task back to generation; that
//! decision belongs to the run loop and a person. This module only reports it.

use std::path::Path;

use molly_complexity::structure::{ProbeResult, compare};
use serde_json::{Value, json};

use crate::Finding;
use crate::baseline::{BaselineReceipt, NOTE};
use crate::input::Files;
use crate::observations;
use crate::receipt;
use crate::review::{Review, ReviewError, Reviewer};

pub const SCHEMA_VERSION: &str = "tarpit-delta.v1";

#[derive(Clone, Debug)]
pub struct DeltaReceipt {
    pub model: String,
    pub tier: &'static str,
    pub provider: &'static str,
    pub baseline_receipt_sha256: Option<String>,
    pub files: Vec<(String, Option<String>, Option<String>)>,
    pub structure: ProbeResult,
    pub review: Result<Review, ReviewError>,
    pub new: Vec<Finding>,
    pub carried: Vec<Finding>,
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

/// Line pairs the diff may compare after the common start and end are removed.
pub const MAX_DIFF_CELLS: usize = 16_000_000;

fn lines(bytes: &[u8]) -> Vec<&[u8]> {
    bytes.split(|byte| *byte == b'\n').collect()
}

/// For each after line (0-based), the before line it is an unchanged copy of, by a longest
/// common subsequence of whole lines.
pub fn line_map(before: &[u8], after: &[u8]) -> Vec<Option<usize>> {
    let (old, new) = (lines(before), lines(after));
    let mut map = vec![None; new.len()];
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    for (index, slot) in map.iter_mut().enumerate().take(prefix) {
        *slot = Some(index);
    }
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    for offset in 1..=suffix {
        map[new.len() - offset] = Some(old.len() - offset);
    }

    let (a, b) = (
        &old[prefix..old.len() - suffix],
        &new[prefix..new.len() - suffix],
    );
    if a.is_empty() || b.is_empty() || a.len().saturating_mul(b.len()) > MAX_DIFF_CELLS {
        return map;
    }
    // lengths[i][j]: LCS length of a[i..] and b[j..].
    let width = b.len() + 1;
    let mut lengths = vec![0u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lengths[i * width + j] = if a[i] == b[j] {
                lengths[(i + 1) * width + j + 1] + 1
            } else {
                lengths[(i + 1) * width + j].max(lengths[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            map[prefix + j] = Some(prefix + i);
            i += 1;
            j += 1;
        } else if lengths[(i + 1) * width + j] >= lengths[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    map
}

fn rank(severity: &str) -> u8 {
    if severity == "blocking" { 1 } else { 0 }
}

fn lookup<'a>(files: &'a Files, path: &str) -> Option<&'a [u8]> {
    files
        .iter()
        .rev()
        .find(|(known, _)| known == path)
        .and_then(|(_, bytes)| bytes.as_deref())
}

/// Split `findings` into new and carried against `baseline`.
pub fn classify(
    findings: &[Finding],
    before: &Files,
    after: &Files,
    baseline: &BaselineReceipt,
) -> (Vec<Finding>, Vec<Finding>) {
    let mut used: Vec<(String, usize)> = Vec::new();
    let mut new = Vec::new();
    let mut carried = Vec::new();

    let mut maps: Vec<(String, Vec<Option<usize>>)> = Vec::new();

    for finding in findings {
        let before_bytes = lookup(before, &finding.path);
        let matched = baseline.reviewed(&finding.path).and_then(|(file, review)| {
            if before_bytes.map(sha256).as_deref() != Some(file.sha256.as_str()) {
                return None;
            }
            let after_bytes = lookup(after, &finding.path)?;
            if !maps.iter().any(|(path, _)| *path == finding.path) {
                maps.push((finding.path.clone(), line_map(&file.bytes, after_bytes)));
            }
            let map = &maps.iter().find(|(path, _)| *path == finding.path)?.1;
            let after_index = usize::try_from(finding.line).ok()?.checked_sub(1)?;
            let before_line = i64::try_from((*map.get(after_index)?)? + 1).ok()?;
            review.findings.iter().enumerate().position(|(index, old)| {
                old.line == before_line
                    && old.code == finding.code
                    && old.classification == finding.classification
                    && rank(&finding.severity) <= rank(&old.severity)
                    && !used.contains(&(finding.path.clone(), index))
            })
        });
        match matched {
            Some(index) => {
                used.push((finding.path.clone(), index));
                carried.push(finding.clone());
            }
            None => new.push(finding.clone()),
        }
    }

    (new, carried)
}

/// Review the change from `before` (the baseline bytes; `None` for a new file) to `after`.
pub fn delta(
    reviewer: &Reviewer<'_>,
    task: &str,
    before: &Files,
    after: &Files,
    baseline: &BaselineReceipt,
    baseline_receipt_sha256: Option<&str>,
) -> DeltaReceipt {
    let structure = compare(
        &observations::snapshot(before),
        &observations::snapshot(after),
    );
    let packet = observations::from(&structure, before, after);
    let review = reviewer.review(task, before, after, Some(packet));
    let (new, carried) = match &review {
        Ok(review) => classify(&review.findings, before, after, baseline),
        Err(_) => (Vec::new(), Vec::new()),
    };
    let mut paths: Vec<String> = before
        .iter()
        .chain(after.iter())
        .map(|(path, _)| path.clone())
        .collect();
    paths.sort();
    paths.dedup();
    let files = paths
        .into_iter()
        .map(|path| {
            let before_sha = lookup(before, &path).map(sha256);
            let after_sha = lookup(after, &path).map(sha256);
            (path, before_sha, after_sha)
        })
        .collect();

    DeltaReceipt {
        model: reviewer.model.clone(),
        tier: reviewer.tier.as_str(),
        provider: reviewer.provider.kind().as_str(),
        baseline_receipt_sha256: baseline_receipt_sha256.map(str::to_owned),
        files,
        structure,
        review,
        new,
        carried,
    }
}

impl DeltaReceipt {
    /// Accidental findings the change added.
    pub fn new_accidental(&self) -> Vec<Finding> {
        self.new
            .iter()
            .filter(|finding| finding.is_accidental())
            .cloned()
            .collect()
    }

    /// `review_failed`, `new_accidental_found` or `no_new_accidental`.
    pub fn outcome(&self) -> &'static str {
        if self.review.is_err() {
            "review_failed"
        } else if self.new_accidental().is_empty() {
            "no_new_accidental"
        } else {
            "new_accidental_found"
        }
    }

    pub fn to_value(&self) -> Value {
        let (review, error) = match &self.review {
            Ok(review) => (review.to_value(), Value::Null),
            Err(error) => (Value::Null, json!(error.to_string())),
        };
        let list =
            |findings: &[Finding]| findings.iter().map(Finding::to_value).collect::<Vec<_>>();
        let files: Vec<Value> = self
            .files
            .iter()
            .map(|(path, before, after)| json!({"path": path, "before_sha256": before, "after_sha256": after}))
            .collect();

        json!({
            "schema_version": SCHEMA_VERSION,
            "stage": "critique",
            "note": NOTE,
            "model": self.model,
            "tier": self.tier,
            "provider": self.provider,
            "baseline_receipt_sha256": self.baseline_receipt_sha256,
            "files": files,
            "structure": {
                "status": self.structure.status.as_str(),
                "headline": self.structure.headline,
            },
            "outcome": self.outcome(),
            "review": review,
            "error": error,
            "new_findings": list(&self.new),
            "carried_findings": list(&self.carried),
            "new_accidental": list(&self.new_accidental()),
        })
    }

    /// Write the receipt and return the SHA-256 of its bytes.
    pub fn write(&self, path: &Path) -> std::io::Result<String> {
        receipt::write(path, &self.to_value())
    }
}
