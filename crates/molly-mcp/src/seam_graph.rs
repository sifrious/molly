//! `graph`, ported from `src/Actions/ProjectSeamGraph.php`. [`molly_seams::graph_read`] reads the
//! catalogue, the packs and the lock. This module reads the one optional revision. Writes nothing.
//!
//! A saved state this port cannot answer with PHP's exact bytes ends in an explicit
//! `SEAM_OPERATION_UNAVAILABLE` error, never in a guess.

use std::collections::HashMap;
use std::path::Path;

use molly_phpjson::{Key, Value as Php, key_from_str};
use molly_seams::graph_project::{
    Attempt, Candidate, Frozen, Inspection, MAX_ATTEMPTS, RevisionInput, Row,
};
use molly_seams::graph_workspace::target;
use molly_seams::packs::sha256_hex;
use molly_seams::{SeamError, graph_read};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

use crate::connections::open_database;
use crate::seam_run_guard::{test_digest, verify_artifacts};
use crate::seam_run_progress::{Progress, Standing, of};
use crate::seam_run_store::{self as store, Revision, RunRow};
use crate::seam_run_value::{Failure, at, canonical, get, text, to_json};
use crate::seam_runs::{inspect_revision, process_environment, redacted_report};
use crate::server::MollyConfig;

/// `ProjectSeamGraph::handle`.
pub fn graph(
    config: &MollyConfig,
    workspace: &str,
    revision: Option<&str>,
) -> Result<Value, SeamError> {
    graph_read::graph_with(&config.package_root, workspace, |workspace, root| {
        revision
            .map(|id| {
                revision_input(config, workspace, root, id)
                    .map_err(|failure| failure.into_seam("graph"))
            })
            .transpose()
    })
}

/// `SeamRevision::progress($steps)`.
fn progress(db: &Connection, revision: &Revision, steps: &[String]) -> Result<Progress, Failure> {
    let attempts = store::attempts(db, revision.task_id.as_deref())?;
    let superseded = store::superseded(db, revision)?;

    of(
        &Standing {
            steps,
            written: revision.task_id.is_some(),
            cancel_requested: revision.cancel_requested,
            superseded,
            acknowledgement: revision.acknowledgement.as_ref(),
        },
        &attempts,
    )
}

/// `ProjectSeamGraph::attempts` and the total: the newest runs of the task, newest first.
fn attempts(db: &Connection, revision: &Revision) -> Result<(Vec<Attempt>, usize), Failure> {
    let database = |error: rusqlite::Error| {
        Failure::closed(format!(
            "the application database could not be read: {error}"
        ))
    };
    let Some(task) = revision.task_id.as_deref() else {
        return Ok((Vec::new(), 0));
    };
    let exists = db
        .query_row(
            "select 1 from molly_tasks where id = ?1 limit 1",
            [task],
            |_| Ok(()),
        )
        .optional()
        .map_err(database)?;
    if exists.is_none() {
        return Ok((Vec::new(), 0));
    }
    let total: i64 = db
        .query_row(
            "select count(*) from molly_runs where task_id = ?1",
            [task],
            |row| row.get(0),
        )
        .map_err(database)?;
    let mut statement = db
        .prepare(
            "select id, status, report from molly_runs where task_id = ?1 \
             order by created_at desc, id desc limit ?2",
        )
        .map_err(database)?;
    let rows = statement
        .query_map(rusqlite::params![task, MAX_ATTEMPTS as i64], |row| {
            Ok(RunRow {
                id: row.get(0)?,
                status: row.get(1)?,
                report: row.get(2)?,
                // The graph selects no workspace column, so the cast redacts with no workspace.
                workspace: String::new(),
            })
        })
        .map_err(database)?;
    let environment = process_environment();
    let mut attempts = Vec::new();
    for run in rows {
        let run = run.map_err(database)?;
        attempts.push(Attempt {
            report: redacted_report(&run, &environment)?,
            id: run.id,
            status: run.status,
        });
    }

    Ok((attempts, usize::try_from(total).unwrap_or(0)))
}

/// `$value[$a][$b] ?? null` of the saved snapshot, converted to JSON.
fn snapshot_value(snapshot: &Php, path: &[&str], what: &str) -> Result<Value, Failure> {
    let value = at(snapshot, path).ok_or_else(|| {
        Failure::closed(format!(
            "the saved snapshot has no {what}, where PHP raises an exception."
        ))
    })?;
    to_json(value)
}

fn revision_input(
    config: &MollyConfig,
    workspace: &str,
    root: &Path,
    id: &str,
) -> Result<RevisionInput, Failure> {
    let db = open_database(config)
        .map_err(|message| Failure::Seam(Box::new(SeamError::from_message(&message))))?;
    let revision = store::find(&db, id)?.ok_or_else(|| {
        Failure::Seam(Box::new(SeamError::new(
            "PLAN_REVISION_STALE",
            "No saved seam revision has this ID.",
            id,
        )))
    })?;
    let snapshot = &revision.snapshot;
    // The digest comes first: a snapshot that fails it is not read for anything, its workspace included.
    let valid = sha256_hex(canonical(snapshot)?.as_bytes()) == revision.digest;
    if valid {
        match get(snapshot, "workspace") {
            None => {
                return Err(Failure::closed(
                    "the saved snapshot has no workspace, where PHP raises an exception.",
                ));
            }
            Some(Php::Str(saved)) if saved == workspace => {}
            Some(_) => {
                return Err(Failure::Seam(Box::new(SeamError::new(
                    "WORKSPACE_MISMATCH",
                    "This revision belongs to another workspace. Pass its workspace or choose a revision from this one.",
                    "workspace",
                ))));
            }
        }
    }
    // Without a verified snapshot the steps are unknown, so the status is unknown too. The results come from the attempts.
    let steps = if valid {
        store::step_ids(snapshot)?
    } else {
        Vec::new()
    };
    let progress = progress(&db, &revision, &steps)?;
    let results = Php::Array(progress.results.clone());
    let (attempts, attempts_total) = attempts(&db, &revision)?;
    let row = Row {
        id: revision.id.clone(),
        number: revision.number,
        digest: revision.digest.clone(),
        status: valid.then(|| progress.status.to_owned()),
        plan_id: revision.plan_id.clone(),
        task_id: revision.task_id.clone(),
        seam_id: revision.seam_id.clone(),
    };
    let mut input = RevisionInput {
        row,
        results: to_json(&results)?,
        results_sha256: sha256_hex(canonical(&results)?.as_bytes()),
        attempts,
        attempts_total,
        frozen: None,
    };
    if !valid {
        return Ok(input);
    }
    let inspected = inspect_revision(config, &db, &revision, &progress)?;
    let field = |name: &str| inspected.get(&key_from_str(name));
    let candidate = match field("candidate") {
        Some(Php::Array(candidate)) => {
            let candidate = to_json(&Php::Array(candidate.clone()))?;
            Some(Candidate {
                tree_digest: candidate.get("tree_digest").cloned().unwrap_or(Value::Null),
                files: candidate
                    .get("files")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!([])),
            })
        }
        _ => None,
    };
    let next_step = match field("next_step") {
        Some(step) => at(step, &["id"]).map_or(Ok(Value::Null), to_json)?,
        None => Value::Null,
    };
    let inspection = Inspection {
        completed: matches!(field("completed"), Some(Php::Bool(true))),
        blockers: field("blockers").map_or(Ok(Value::Null), to_json)?,
        allowed_actions: field("allowed_actions").map_or(Ok(Value::Null), to_json)?,
        next_step,
        guard_error: text(field("guard_error")).map(str::to_owned),
        candidate,
    };
    let contract = snapshot_value(snapshot, &["preview", "contract"], "preview.contract")?;
    let steps_value = snapshot_value(snapshot, &["pack", "plan", "steps"], "pack.plan.steps")?;
    let Value::Array(frozen_steps) = steps_value else {
        return Err(Failure::closed("the saved plan steps are not a list."));
    };
    let test_path = contract
        .get("test_path")
        .and_then(Value::as_str)
        .ok_or_else(|| Failure::closed("the saved contract has no test_path text."))?
        .to_owned();
    let path = contract
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| Failure::closed("the saved contract has no path text."))?
        .to_owned();
    let mut verified = HashMap::new();
    for (key, result) in progress.results.iter() {
        let artifacts =
            get(result, "artifacts").filter(|artifacts| matches!(artifacts, Php::Array(_)));
        let proven = match verify_artifacts(artifacts, workspace) {
            Ok(()) => true,
            Err(crate::seam_run_guard::Stop::Code(_)) => false,
            Err(crate::seam_run_guard::Stop::Closed(failure)) => return Err(failure),
        };
        verified.insert(key_text(key), proven);
    }
    let current = test_digest(workspace, &test_path).ok().flatten();
    input.frozen = Some(Box::new(Frozen {
        inspection,
        artifacts_verified: verified,
        steps: frozen_steps,
        pack_digest: snapshot_value(snapshot, &["pack", "digest"], "pack.digest")?,
        test_sha256: snapshot_value(snapshot, &["preview", "sha256"], "preview.sha256")?,
        test_current_sha256: current,
        baseline_files: snapshot_value(snapshot, &["baseline", "files"], "baseline.files")?,
        baseline_tree_digest: snapshot_value(
            snapshot,
            &["baseline", "tree_digest"],
            "baseline.tree_digest",
        )?,
        target: target(root, &path).map_err(Failure::from)?,
        contract,
    }));

    Ok(input)
}

fn key_text(key: &Key) -> String {
    key.to_text()
}
