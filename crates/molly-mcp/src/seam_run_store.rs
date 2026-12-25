//! Reads the saved records a seam revision needs from the application database, the way
//! `Sifrious\Molly\Models\SeamRevision`, `Plan`, `Task` and `Run` do. The connection is read-only.
//! The JSON columns keep PHP array semantics through `molly-phpjson`.

use molly_phpjson::{Value, decode};
use rusqlite::{Connection, OptionalExtension, types::ValueRef};

use crate::seam_run_progress::Attempt;
use crate::seam_run_value::Failure;

/// One row of `molly_seam_revisions`.
#[derive(Debug, Clone)]
pub struct Revision {
    pub id: String,
    pub plan_id: String,
    pub seam_id: String,
    pub number: i64,
    pub digest: String,
    /// The cast `snapshot` column, an array.
    pub snapshot: Value,
    pub task_id: Option<String>,
    pub cancel_requested: bool,
    /// The cast `handoff_acknowledgement` column.
    pub acknowledgement: Option<Value>,
}

/// The planning decisions of `molly_plans` that a snapshot freezes.
#[derive(Debug, Clone)]
pub struct PlanRow {
    pub answers: Value,
    pub guide_version: Value,
    pub review_mode: Value,
}

/// One run of a task, as `Task::runs()` lists it.
#[derive(Debug, Clone)]
pub struct RunRow {
    pub id: String,
    pub status: String,
    /// The column text. `Run`'s cast redacts it when it is read.
    pub report: Option<String>,
    pub workspace: String,
}

fn database(error: rusqlite::Error) -> Failure {
    Failure::closed(format!(
        "the application database could not be read: {error}"
    ))
}

/// `json_decode($text, true)` for a cast column: `None` when the text is not valid JSON.
fn cast(text: Option<String>) -> Option<Value> {
    decode(&text?, 512).ok()
}

/// `SeamRevision::find($id)`.
pub fn find(db: &Connection, id: &str) -> Result<Option<Revision>, Failure> {
    let row = db
        .query_row(
            "select id, plan_id, seam_id, number, digest, snapshot, task_id, \
             cancel_requested_at is not null, handoff_acknowledgement \
             from molly_seam_revisions where id = ?1 limit 1",
            [id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, bool>(7)?,
                    row.get::<_, Option<String>>(8)?,
                ))
            },
        )
        .optional()
        .map_err(database)?;
    let Some((
        id,
        plan_id,
        seam_id,
        number,
        digest,
        snapshot,
        task_id,
        cancel_requested,
        acknowledgement,
    )) = row
    else {
        return Ok(None);
    };
    let snapshot = cast(snapshot)
        .filter(|value| matches!(value, Value::Array(_)))
        .ok_or_else(|| {
            Failure::closed(
                "the saved snapshot is not a JSON object, where PHP raises an exception.",
            )
        })?;
    let acknowledgement = match acknowledgement {
        None => None,
        Some(text) => match cast(Some(text)) {
            Some(Value::Null) => None,
            Some(value @ Value::Array(_)) => Some(value),
            _ => {
                return Err(Failure::closed(
                    "the saved handoff acknowledgement is not a JSON object.",
                ));
            }
        },
    };

    Ok(Some(Revision {
        id,
        plan_id,
        seam_id,
        number,
        digest,
        snapshot,
        task_id,
        cancel_requested,
        acknowledgement,
    }))
}

/// `SeamRevision::attempts()`: the runs of the task that have a `seam` report, oldest first.
pub fn attempts(db: &Connection, task_id: Option<&str>) -> Result<Vec<Attempt>, Failure> {
    let Some(task_id) = task_id else {
        return Ok(Vec::new());
    };
    let mut statement = db
        .prepare(
            "select id, status, report from molly_runs where task_id = ?1 \
             and json_extract(report, '$.\"seam\"') is not null order by created_at asc, id asc",
        )
        .map_err(database)?;
    let rows = statement
        .query_map([task_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(database)?;
    let mut attempts = Vec::new();
    for row in rows {
        let (id, status, report) = row.map_err(database)?;
        let report = decode(&report, 512).map_err(|error| {
            Failure::closed(format!(
                "a saved attempt report is not valid JSON ({error})."
            ))
        })?;
        attempts.push(Attempt { id, status, report });
    }

    Ok(attempts)
}

/// Whether a revision of the same plan and seam has a higher number.
pub fn superseded(db: &Connection, revision: &Revision) -> Result<bool, Failure> {
    db.query_row(
        "select exists(select 1 from molly_seam_revisions where plan_id = ?1 and seam_id = ?2 and number > ?3)",
        rusqlite::params![revision.plan_id, revision.seam_id, revision.number],
        |row| row.get::<_, bool>(0),
    )
    .map_err(database)
}

/// `$revision->plan`: the planning decisions, or `None` when the plan row is gone.
pub fn plan(db: &Connection, plan_id: &str) -> Result<Option<PlanRow>, Failure> {
    let row = db
        .query_row(
            "select answers, guide_version, review_mode from molly_plans where id = ?1 limit 1",
            [plan_id],
            |row| {
                let text = |index: usize| -> rusqlite::Result<Value> {
                    Ok(match row.get_ref(index)? {
                        ValueRef::Text(bytes) => {
                            Value::Str(String::from_utf8_lossy(bytes).into_owned())
                        }
                        _ => Value::Null,
                    })
                };
                Ok((row.get::<_, Option<String>>(0)?, text(1)?, text(2)?))
            },
        )
        .optional()
        .map_err(database)?;

    Ok(row.map(|(answers, guide_version, review_mode)| PlanRow {
        answers: cast(answers).unwrap_or(Value::Null),
        guide_version,
        review_mode,
    }))
}

/// `Task::runs()` of the revision's task, or an empty list when the task row is missing.
pub fn task_runs(db: &Connection, task_id: Option<&str>) -> Result<Vec<RunRow>, Failure> {
    let Some(task_id) = task_id else {
        return Ok(Vec::new());
    };
    let exists = db
        .query_row(
            "select 1 from molly_tasks where id = ?1 limit 1",
            [task_id],
            |_| Ok(()),
        )
        .optional()
        .map_err(database)?;
    if exists.is_none() {
        return Ok(Vec::new());
    }
    let mut statement = db
        .prepare(
            "select id, status, report, workspace from molly_runs where task_id = ?1 \
             order by created_at asc, id asc",
        )
        .map_err(database)?;
    let rows = statement
        .query_map([task_id], |row| {
            Ok(RunRow {
                id: row.get(0)?,
                status: row.get(1)?,
                report: row.get(2)?,
                workspace: row.get(3)?,
            })
        })
        .map_err(database)?;
    rows.collect::<Result<_, _>>().map_err(database)
}

/// The steps of the snapshot as ids, each a string. `$snapshot['pack']['plan']['steps'] ?? []`.
pub fn step_ids(snapshot: &Value) -> Result<Vec<String>, Failure> {
    use crate::seam_run_value::{at, get, text};
    let Some(steps) = at(snapshot, &["pack", "plan", "steps"]) else {
        return Ok(Vec::new());
    };
    let Value::Array(steps) = steps else {
        return Err(Failure::closed("the saved plan steps are not a list."));
    };
    steps
        .iter()
        .map(|(_, step)| {
            text(get(step, "id"))
                .map(str::to_owned)
                .ok_or_else(|| Failure::closed("a saved plan step has no string id."))
        })
        .collect()
}
