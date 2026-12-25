//! Saved seam revisions and their runs: `preview`, `status` and `report`
//! (`src/Actions/SeamWorkflow.php` and `src/Actions/InspectSeamRun.php`), the
//! `molly://seam-runs/{revision}` resource (`src/Mcp/SeamRunResource.php`) and
//! `seam-instructions-prompt` (`src/Mcp/SeamInstructionsPrompt.php`).
//!
//! Everything is read from the application database (read-only), the workspace files and git.
//! A saved state this port cannot answer with PHP's exact bytes ends in an explicit
//! `SEAM_OPERATION_UNAVAILABLE` error (see [`Failure::Closed`]), never in a guess. The pieces live
//! in `seam_run_store` (rows), `seam_run_progress` (`SeamProgress::of`), `seam_run_decision`
//! (`DecideRunCompletion::forSeam`) and `seam_run_guard` (the guard and the evidence checks).

use molly_phpjson::{Array, Key, Options, Value, encode, key_from_str};
use molly_redaction::{DotenvError, EnvPair, Redactor, WorkspaceEnv, read_workspace_env};
use molly_seams::SeamError;
use rusqlite::Connection;
use serde_json::{Map, Value as Json, json};

use crate::connections::open_database;
use crate::seam_error::answered;
use crate::seam_run_decision::for_seam;
use crate::seam_run_guard::{Snapshot, Stop, candidate};
use crate::seam_run_progress::{Progress, Standing, of};
use crate::seam_run_store::{self as store, Revision};
use crate::seam_run_value::{Failure, at, canonical, get, is_text, list, sha256, string, to_json};
use crate::server::MollyConfig;

const NOT_FOUND: &str = "No saved seam revision has this ID.";

fn not_found(id: &str) -> Failure {
    Failure::Seam(Box::new(SeamError::new(
        "PLAN_REVISION_STALE",
        NOT_FOUND,
        id,
    )))
}

fn open(config: &MollyConfig) -> Result<Connection, Failure> {
    open_database(config)
        .map_err(|message| Failure::Seam(Box::new(SeamError::from_message(&message))))
}

/// `SeamRevision::find($id)` or `PLAN_REVISION_STALE`.
fn find(db: &Connection, id: &str) -> Result<Revision, Failure> {
    store::find(db, id)?.ok_or_else(|| not_found(id))
}

/// `SeamRevision::progress()`.
fn progress(db: &Connection, revision: &Revision) -> Result<Progress, Failure> {
    let steps = store::step_ids(&revision.snapshot)?;
    let attempts = store::attempts(db, revision.task_id.as_deref())?;
    let superseded = store::superseded(db, revision)?;
    of(
        &Standing {
            steps: &steps,
            written: revision.task_id.is_some(),
            cancel_requested: revision.cancel_requested,
            superseded,
            acknowledgement: revision.acknowledgement.as_ref(),
        },
        &attempts,
    )
}

fn put(array: &mut Array, key: &str, value: Value) {
    array.set(key_from_str(key), value);
}

/// `InspectSeamRun::inspect`.
pub fn inspect_revision(
    config: &MollyConfig,
    db: &Connection,
    revision: &Revision,
    progress: &Progress,
) -> Result<Array, Failure> {
    let snapshot = Snapshot::read(&revision.snapshot)?;
    let decision = for_seam(snapshot.policies, &progress.results)?;
    let step = at(&revision.snapshot, &["pack", "plan", "steps"]).and_then(|steps| match steps {
        Value::Array(steps) => i64::try_from(progress.cursor)
            .ok()
            .and_then(|cursor| steps.get(&Key::Int(cursor))),
        _ => None,
    });
    let step = step.filter(|step| !matches!(step, Value::Null));
    let mut blockers = decision.blockers.clone();
    let mut guard_error = None;
    let current = match candidate(config, db, revision, &snapshot, progress) {
        Ok(current) => Some(current),
        Err(Stop::Code(code)) => {
            blockers.push(code.clone());
            guard_error = Some(code);
            None
        }
        Err(Stop::Closed(failure)) => return Err(failure),
    };
    let mut allowed: Vec<&str> =
        if matches!(progress.status, "superseded" | "cancelled" | "cancelling") {
            vec![]
        } else if progress.active_run_id.is_some() {
            vec!["status", "cancel", "resume"]
        } else if revision.task_id.is_none() {
            vec!["preview", "write", "cancel"]
        } else if step.is_none() {
            vec!["report"]
        } else if step.is_some_and(|step| is_text(step, &["id"], "handoff")) {
            vec!["acknowledge", "advance", "cancel"]
        } else {
            vec!["advance", "cancel"]
        };
    if current.is_none() {
        allowed = vec!["report", "revise"];
    }

    let completed = progress.status == "completed"
        && step.is_none()
        && decision.completed
        && blockers.is_empty();
    let mut result = Array::new();
    put(&mut result, "revision_id", string(&revision.id));
    put(&mut result, "plan_id", string(&revision.plan_id));
    put(&mut result, "seam_id", string(&revision.seam_id));
    put(&mut result, "revision", Value::Int(revision.number));
    put(&mut result, "revision_digest", string(&revision.digest));
    put(&mut result, "status", string(progress.status));
    put(&mut result, "completed", Value::Bool(completed));
    put(
        &mut result,
        "task_id",
        revision.task_id.as_deref().map_or(Value::Null, string),
    );
    put(
        &mut result,
        "active_run_id",
        progress
            .active_run_id
            .as_deref()
            .map_or(Value::Null, string),
    );
    put(
        &mut result,
        "next_step",
        step.cloned().unwrap_or(Value::Null),
    );
    put(
        &mut result,
        "allowed_actions",
        list(allowed.into_iter().map(string).collect()),
    );
    put(
        &mut result,
        "blockers",
        list(blockers.iter().map(|code| string(code)).collect()),
    );
    put(&mut result, "checks", Value::Array(decision.outcomes));
    put(
        &mut result,
        "results",
        Value::Array(progress.results.clone()),
    );
    put(&mut result, "baseline", snapshot.baseline.clone());
    put(
        &mut result,
        "candidate",
        current.clone().map_or(Value::Null, Value::Array),
    );
    put(
        &mut result,
        "guard_error",
        guard_error.as_deref().map_or(Value::Null, string),
    );
    put(
        &mut result,
        "instruction_digest",
        string(snapshot.pack_digest),
    );
    put(&mut result, "test_digest", string(snapshot.preview_sha256));

    let cleanup_passed = is_text(
        &Value::Array(progress.results.clone()),
        &["cleanup", "state"],
        "PASS",
    );
    if let (true, Some(current)) = (cleanup_passed, &current) {
        let mut evidence = Array::new();
        for (key, value) in progress.results.iter() {
            let named = snapshot
                .policies
                .iter()
                .any(|(policy, _)| policy == key && policy.to_text() != "handoff");
            if named {
                evidence.set(key.clone(), value.clone());
            }
        }
        let mut handoff = Array::new();
        put(&mut handoff, "schema_version", Value::Int(1));
        put(&mut handoff, "revision_id", string(&revision.id));
        put(&mut handoff, "revision_digest", string(&revision.digest));
        put(
            &mut handoff,
            "candidate_digest",
            current
                .get(&key_from_str("tree_digest"))
                .cloned()
                .unwrap_or(Value::Null),
        );
        put(
            &mut handoff,
            "evidence_digest",
            string(&sha256(canonical(&Value::Array(evidence))?.as_bytes())),
        );
        put(
            &mut handoff,
            "next_action",
            string(
                "Verify the referenced artifacts and acknowledge these exact digests. This acknowledgement does not replace verification.",
            ),
        );
        put(&mut result, "handoff", Value::Array(handoff));
    }

    Ok(result)
}

/// The secrets of the process environment, in the order `Redactor::of_process` reads them.
pub fn process_environment() -> Vec<EnvPair> {
    std::env::vars_os()
        .flat_map(|(name, value)| {
            let name = name.to_string_lossy().into_owned();
            let lossy = value.to_string_lossy().into_owned().into_bytes();
            [(name.clone(), lossy), (name, value.into_encoded_bytes())]
        })
        .collect()
}

/// `$run->report`: the saved report, redacted for the run's workspace when it is read.
pub fn redacted_report(run: &store::RunRow, environment: &[EnvPair]) -> Result<Json, Failure> {
    let Some(Value::Array(report)) = run
        .report
        .as_deref()
        .and_then(|text| molly_phpjson::decode(text, 512).ok())
    else {
        return Ok(Json::Null);
    };
    let workspace = if run.workspace.is_empty() {
        WorkspaceEnv::Absent
    } else {
        match read_workspace_env(Some(std::path::Path::new(&run.workspace))) {
            Ok(workspace) => workspace,
            Err(DotenvError::Invalid) => WorkspaceEnv::Invalid,
            Err(DotenvError::Unsupported(form)) => {
                return Err(Failure::closed(format!(
                    "the .env of a run workspace uses {form}, which the Rust redactor does not resolve."
                )));
            }
        }
    };

    Ok(Redactor::new(environment, &workspace).value(&to_json(&Value::Array(report))?))
}

/// `InspectSeamRun::handle`.
fn handle(config: &MollyConfig, id: &str) -> Result<(Revision, Map<String, Json>), Failure> {
    let db = open(config)?;
    let revision = find(&db, id)?;
    let progress = progress(&db, &revision)?;
    let inspected = inspect_revision(config, &db, &revision, &progress)?;
    let Json::Object(mut map) = to_json(&Value::Array(inspected))? else {
        return Err(Failure::closed("the inspection result is not an object."));
    };
    let environment = process_environment();
    let mut attempts = Vec::new();
    for run in store::task_runs(&db, revision.task_id.as_deref())? {
        attempts.push(json!({"id": run.id, "status": run.status, "report": redacted_report(&run, &environment)?}));
    }
    map.insert("attempts".to_owned(), Json::Array(attempts));

    Ok((revision, map))
}

/// `preview`, `status` and `report` for one saved revision.
pub fn read(config: &MollyConfig, operation: &str, revision: &str) -> Result<Json, SeamError> {
    let run = || -> Result<Json, Failure> {
        let (row, mut map) = handle(config, revision)?;
        if operation == "preview" {
            let needed = |path: &[&str]| {
                let mut value = &row.snapshot;
                for key in path {
                    value = get(value, key).ok_or_else(|| {
                        Failure::closed(format!(
                            "the saved snapshot has no {}, where PHP raises an exception.",
                            path.join(".")
                        ))
                    })?;
                }
                to_json(value)
            };
            map.insert("preview".to_owned(), needed(&["preview"])?);
            map.insert(
                "instructions".to_owned(),
                needed(&["pack", "files", "instructions.md"])?,
            );
            map.insert("steps".to_owned(), needed(&["pack", "plan", "steps"])?);
        }
        Ok(Json::Object(map))
    };

    run().map_err(|failure| failure.into_seam(operation))
}

/// `InspectSeamRun::handle`, for the `molly://seam-runs/{revision}` resource.
pub fn inspect(config: &MollyConfig, revision: &str) -> Result<Json, SeamError> {
    handle(config, revision)
        .map(|(_, map)| Json::Object(map))
        .map_err(|failure| failure.into_seam("status"))
}

const MODEL: &str = "Sifrious\\Molly\\Models\\SeamRevision";

/// The text of `SeamInstructionsPrompt::handle`, or the exception message PHP would raise.
pub fn instructions_prompt(config: &MollyConfig, revision: Option<&str>) -> Result<String, String> {
    instructions_prompt_value(
        config,
        revision
            .map(|id| serde_json::Value::String(id.to_owned()))
            .as_ref(),
    )
}

/// `instructions_prompt` for the raw `revision` argument. `$request->get('revision')` returns
/// whatever JSON the client sent, and `SeamRevision::findOrFail` words its error by that value.
/// An argument of another type than a string, an integer or null is refused, not guessed.
pub fn instructions_prompt_value(
    config: &MollyConfig,
    revision: Option<&Json>,
) -> Result<String, String> {
    let closed = |failure: Failure| answered(failure.into_seam("prompt")).full_message();
    let db = open(config).map_err(closed)?;
    let row = match revision {
        Some(Json::String(id)) => store::find(&db, id).map_err(closed)?,
        None | Some(Json::Null | Json::Number(_)) => None,
        Some(_) => {
            return Err(closed(Failure::closed(
                "findOrFail treats a boolean, float, list or object revision differently, and the Rust server does not port that.",
            )));
        }
    };
    let Some(row) = row else {
        return Err(match revision {
            Some(Json::String(id)) => format!("No query results for model [{MODEL}] {id}"),
            Some(Json::Number(number)) if number.is_i64() || number.is_u64() => {
                format!("No query results for model [{MODEL}] {number}")
            }
            Some(Json::Number(_)) => {
                return Err(closed(Failure::closed(
                    "a float revision is worded by PHP's float printing.",
                )));
            }
            _ => format!("No query results for model [{MODEL}]."),
        });
    };
    let reason = |what: &str| {
        closed(Failure::closed(format!(
            "the saved snapshot has no {what}, where PHP raises an exception."
        )))
    };
    let contents = match at(
        &row.snapshot,
        &["pack", "files", "instructions.md", "contents"],
    ) {
        Some(Value::Str(contents)) => contents,
        _ => return Err(reason("pack.files.instructions.md.contents text")),
    };
    let mut contract = &row.snapshot;
    for key in ["preview", "contract"] {
        contract = get(contract, key).ok_or_else(|| reason("preview.contract"))?;
    }
    let pretty = encode(
        contract,
        Options {
            pretty_print: true,
            escape_unicode: true,
            ..Options::default()
        },
    )
    .map_err(|error| {
        closed(Failure::closed(format!(
            "PHP would raise a JSON error here ({error})."
        )))
    })?;

    Ok(format!(
        "Coordinate this saved revision through molly_seam. Read its status before choosing the next operation. Only executed server evidence advances a required check. Human lock approval remains separate. Do not treat instructions or a recommendation as a receipt.\n\n{contents}\n\nFrozen contract:\n{pretty}\nRevision: {}\nDigest: {}",
        row.id, row.digest
    ))
}
