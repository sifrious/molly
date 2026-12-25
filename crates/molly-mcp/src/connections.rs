//! `molly_connections`, ported from `src/Mcp/MollyConnections.php` and
//! `src/Actions/FindTaskConnections.php`.
//!
//! The task and its saved Amp thread links come from the application database. A live Amp
//! status probe (`amp --version`, `amp top --stream-jsonl`) is not ported: when a task has linked
//! threads and `stored` is not true, the tool fails closed with `AMP_PROBE_UNAVAILABLE`.

use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};

use crate::server::{MollyConfig, ToolOutcome};
use crate::validator::{Failures, Rule, Rules, validate};

const NOT_FOUND: &str = "TASK_NOT_FOUND: No saved task has that name or ID. List saved tasks with php artisan molly:tasks.";

fn rules() -> Rules {
    vec![
        ("task", vec![Rule::Required, Rule::String, Rule::Max(100)]),
        ("stored", vec![Rule::Sometimes, Rule::Boolean]),
    ]
}

/// PHP's `(bool)` for a value the `boolean` rule accepted.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Bool(truth) => *truth,
        Value::Number(number) => number.as_i64() == Some(1),
        Value::String(text) => text == "1",
        _ => false,
    }
}

/// Validates the way `MollyConnections::handle` does and returns Laravel's failures.
pub fn validate_input(input: &Value) -> Failures {
    validate(input, &rules())
}

pub fn call(config: &MollyConfig, arguments: &Value) -> ToolOutcome {
    let failures = validate_input(arguments);
    if !failures.is_empty() {
        return ToolOutcome::Error(failures.joined());
    }
    let task = arguments
        .get("task")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let stored = arguments.get("stored").is_some_and(truthy);
    match find(config, task, !stored) {
        Ok(value) => ToolOutcome::Structured(value),
        Err(message) => ToolOutcome::Error(message),
    }
}

pub(crate) fn open_database(config: &MollyConfig) -> Result<Connection, String> {
    let Some(path) = &config.database else {
        return Err(
            "ENVIRONMENT_UNAVAILABLE: The Rust Molly server was started without --database, so it has no saved tasks to read."
                .to_owned(),
        );
    };
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .map_err(|error| {
        format!("ENVIRONMENT_UNAVAILABLE: Molly could not open the application database: {error}")
    })
}

fn is_uuid(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => *byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

struct Link {
    id: i64,
    task_id: String,
    thread_id: String,
    linked_at: Option<String>,
    latest_task_id: String,
    latest_nickname: Option<String>,
}

/// `FindTaskConnections::handle`.
pub fn find(config: &MollyConfig, reference: &str, refresh: bool) -> Result<Value, String> {
    let db = open_database(config)?;
    let reference = reference.trim().to_lowercase();
    let (task_id, nickname): (String, Option<String>) = if is_uuid(&reference) {
        db.query_row(
            "select id, nickname from molly_tasks where id = ?1 limit 1",
            [&reference],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    } else {
        db.query_row(
            "select id, nickname from molly_tasks where nickname = ?1 limit 1",
            [&reference],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    }
    .map_err(|_| NOT_FOUND.to_owned())?;

    let links = associations(&db, &task_id).map_err(|error| error.to_string())?;
    let thread_ids: Vec<&str> = links
        .iter()
        .take(20)
        .map(|link| link.thread_id.as_str())
        .collect();
    if refresh && !thread_ids.is_empty() {
        return Err(
            "AMP_PROBE_UNAVAILABLE: The Rust Molly server does not probe Amp. Call molly_connections with stored=true, or use the PHP server."
                .to_owned(),
        );
    }
    let (status, reason, observed_at, provider_version) = (
        "not_checked",
        if thread_ids.is_empty() {
            "No Amp threads are linked to this task."
        } else {
            "Check connections to read current Amp status."
        },
        Value::Null,
        Value::Null,
    );

    let mut matches: Vec<Value> = links
        .iter()
        .take(20)
        .map(|link| {
            json!({
                "thread_id": link.thread_id,
                "url": format!("https://ampcode.com/threads/{}", link.thread_id),
                "association": if link.latest_task_id == link.task_id { "latest_recorded" } else { "prior_exact" },
                "association_id": link.id,
                "linked_at": link.linked_at,
                "source": "user",
                "latest_task": {
                    "id": link.latest_task_id,
                    "reference": link.latest_nickname.clone().unwrap_or_else(|| link.latest_task_id.clone()),
                },
                "connection": "unknown",
                "working": null,
                "executor_type": null,
                "reason": null,
            })
        })
        .collect();
    // connected first, then latest_recorded first, then newest association first.
    matches.sort_by(|left, right| {
        let latest = |value: &Value| value["association"] == "latest_recorded";
        latest(right).cmp(&latest(left)).then(
            right["association_id"]
                .as_i64()
                .cmp(&left["association_id"].as_i64()),
        )
    });

    Ok(json!({
        "task_id": task_id,
        "task": nickname.unwrap_or_else(|| task_id.clone()),
        "status": status,
        "reason": reason,
        "observed_at": observed_at,
        "provider_version": provider_version,
        "matches": matches,
        "truncated": links.len() > 20,
        "orb_identity": "unverified",
    }))
}

/// The newest saved link per thread for this task, with the task that currently owns the thread.
fn associations(db: &Connection, task_id: &str) -> rusqlite::Result<Vec<Link>> {
    let mut statement = db.prepare(
        "select association.id, association.task_id, association.thread_id, association.linked_at, \
                current_link.task_id as latest_task_id, latest_task.nickname as latest_nickname \
         from molly_task_threads as association \
         inner join (select max(id) as id from molly_task_threads where task_id = ?1 group by thread_id) as task_latest \
             on association.id = task_latest.id \
         inner join (select thread_id, max(id) as id from molly_task_threads group by thread_id) as thread_latest \
             on association.thread_id = thread_latest.thread_id \
         inner join molly_task_threads as current_link on current_link.id = thread_latest.id \
         inner join molly_tasks as latest_task on latest_task.id = current_link.task_id \
         order by association.id desc limit 21",
    )?;
    let rows = statement.query_map([task_id], |row| {
        Ok(Link {
            id: row.get(0)?,
            task_id: row.get(1)?,
            thread_id: row.get(2)?,
            linked_at: row.get(3)?,
            latest_task_id: row.get(4)?,
            latest_nickname: row.get(5)?,
        })
    })?;
    rows.collect()
}
