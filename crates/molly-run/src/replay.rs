//! A run that is already concluded: its summary, read from the journal, and the posts
//! and status changes that an earlier process missed.

use std::path::{Path, PathBuf};

use molly_redaction::Redactor;
use serde_json::Value;

use crate::durable::Lease;
use crate::journal::{Journal, JournalWriteError};
use crate::{Options, RunError, Summary, tracker};

/// Replay a concluded run from its journal: nothing is re-run, and the tracker
/// only posts and moves what an earlier replay missed.
pub(crate) fn replay(
    options: &Options,
    run_id: &str,
    dir: &Path,
    entries: &[Value],
    conclusion: &Value,
) -> Result<Summary, RunError> {
    // Replaying changes nothing about the run. A tracker that missed a post or a
    // status change earlier gets another try, under the lease, and does only what is
    // missing. When no comment and no status change is pending, skip the lease so
    // concurrent replays exit 0 and a read-only state directory still returns the receipt.
    if let Some(config) = &options.tracker {
        if tracker::has_pending(run_id, entries, &Redactor::of_process()) {
            post_what_is_missing(config, run_id, dir, options.lease_ttl_ms)?;
        }
    }
    Ok(summary_from(
        run_id,
        dir,
        conclusion,
        &options.evidence_root,
        true,
    ))
}

/// Post and move, under the lease, what an earlier process did not.
fn post_what_is_missing(
    config: &tracker::TrackerConfig,
    run_id: &str,
    dir: &Path,
    lease_ttl_ms: u64,
) -> Result<(), RunError> {
    // Same fence as a live run: a stale replay must exit 4, not 0.
    let (lease, _) = Lease::acquire(dir, run_id, lease_ttl_ms)?;
    let posted = Journal::open(dir, run_id, &lease)
        .and_then(|mut journal| tracker::post(config, run_id, &mut journal, &lease));
    let released = lease.release();
    match posted {
        Err(JournalWriteError::Lease(error)) => return Err(RunError::Lease(error)),
        other => {
            released?;
            other?;
        }
    }
    Ok(())
}

pub(crate) fn summary_from(
    run_id: &str,
    dir: &Path,
    conclusion: &Value,
    evidence_root: &Path,
    replayed: bool,
) -> Summary {
    let number = |key: &str| conclusion[key].as_u64().unwrap_or(0);
    let count = |key: &str| usize::try_from(number(key)).unwrap_or(usize::MAX);
    // A token total that no request reported is null in the conclusion, and stays unknown here.
    let reported = |key: &str| conclusion[key].as_u64();

    Summary {
        run_id: run_id.to_owned(),
        verdict: conclusion["verdict"]
            .as_str()
            .unwrap_or("NOT_RUN")
            .to_owned(),
        evidence: existing_evidence(evidence_root, run_id),
        attempts: count("attempts"),
        failed_attempts: count("failed_attempts"),
        model_requests: count("model_requests"),
        prompt_tokens: reported("prompt_tokens"),
        completion_tokens: reported("completion_tokens"),
        accounting: conclusion["accounting"].clone(),
        wall_ms: number("wall_ms"),
        epoch: number("epoch"),
        resumed: conclusion["resumed"] == true,
        replayed,
        state: dir.to_owned(),
        workflow_id: None,
        preflight: conclusion["preflight"]
            .as_array()
            .map(|codes| {
                codes
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        stop: crate::budget::stop_of(conclusion).cloned(),
        warnings: Vec::new(),
    }
}

/// The path of the evidence bundle under `evidence_root`, when that directory exists.
///
/// The bundle is `evidence_root.join(run_id)`. When the bundle is present it is
/// canonicalized (the real path); when it is not, the summary carries an empty path
/// rather than a missing one.
fn existing_evidence(evidence_root: &Path, run_id: &str) -> PathBuf {
    let path = evidence_root.join(run_id);
    if path.is_dir() {
        path.canonicalize().unwrap_or(path)
    } else {
        PathBuf::new()
    }
}
