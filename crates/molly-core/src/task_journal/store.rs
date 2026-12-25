//! The task and run records the journal reads from the SQLite tables the PHP migrations own.
//! The connection is read-only. Eloquent's casts are applied as PHP applies them: `paths` is a
//! JSON array, `source` and `report` are redacted when they are read, and dates print as Carbon
//! prints them.

use molly_phpjson::{Array, Value as Php, decode, key_from_str};
use molly_seams::value::from_php;
use molly_settings::CodedError;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, Row};
use serde_json::Value;

use super::redaction::Redaction;
use super::time::Timestamp;

/// A saved task, with the attributes the journal uses.
pub struct Task {
    pub id: String,
    pub nickname: Option<String>,
    pub prompt: String,
    pub workspace: String,
    pub paths: Value,
    pub test_path: String,
    pub test_digest: Option<String>,
    pub allow_test_edits: bool,
    pub status: String,
    pub source: Value,
    pub stop_requested_at: Option<Timestamp>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

/// A saved run, with the attributes the journal uses.
pub struct Run {
    pub id: String,
    pub status: String,
    pub report: Value,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

fn database_error(error: &rusqlite::Error) -> CodedError {
    CodedError::new(format!("DATABASE_UNREADABLE: {error}"))
}

/// A column as text: text and blobs lossily, numbers as PHP prints them.
fn text(row: &Row<'_>, name: &str) -> Result<Option<String>, CodedError> {
    let reference = row.get_ref(name).map_err(|error| database_error(&error))?;

    Ok(match reference {
        ValueRef::Null => None,
        ValueRef::Integer(number) => Some(number.to_string()),
        ValueRef::Real(number) => Some(molly_settings::text::float_to_string(number)),
        ValueRef::Text(bytes) | ValueRef::Blob(bytes) => {
            Some(String::from_utf8_lossy(bytes).into_owned())
        }
    })
}

fn date(row: &Row<'_>, name: &str) -> Result<Option<Timestamp>, CodedError> {
    text(row, name)?
        .map(|text| Timestamp::parse(&text))
        .transpose()
}

/// Eloquent's `boolean` cast: `(bool) $value`.
fn boolean(row: &Row<'_>, name: &str) -> Result<bool, CodedError> {
    let reference = row.get_ref(name).map_err(|error| database_error(&error))?;

    Ok(match reference {
        ValueRef::Null => false,
        ValueRef::Integer(number) => number != 0,
        ValueRef::Real(number) => number != 0.0,
        ValueRef::Text(bytes) | ValueRef::Blob(bytes) => !(bytes.is_empty() || bytes == b"0"),
    })
}

/// `json_decode($value, true)` of a JSON column: an array, or `None` for anything else.
fn json_array(text: Option<&str>) -> Option<Value> {
    let decoded = decode(text?, 512).ok()?;

    matches!(decoded, Php::Array(_)).then(|| from_php(&decoded))
}

/// The task and run rows of one application database.
pub struct Store {
    connection: Connection,
}

impl Store {
    /// Opens the database read-only.
    pub fn open(path: &str) -> Result<Self, CodedError> {
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|error| {
            CodedError::new(format!(
                "DATABASE_UNREADABLE: Molly could not open {path} ({error}). Pass --database with the application's SQLite file."
            ))
        })?;

        Ok(Self { connection })
    }

    /// The connection, for the lifecycle rows.
    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    fn task_from(row: &Row<'_>, redaction: &Redaction) -> Result<Task, CodedError> {
        let workspace = text(row, "workspace")?.unwrap_or_default();
        let source = match json_array(text(row, "source")?.as_deref()) {
            Some(source) => redaction.value(&source, Some(&workspace))?,
            None => Value::Null,
        };

        Ok(Task {
            id: text(row, "id")?.unwrap_or_default(),
            nickname: text(row, "nickname")?,
            prompt: text(row, "prompt")?.unwrap_or_default(),
            paths: json_array(text(row, "paths")?.as_deref()).unwrap_or(Value::Null),
            test_path: text(row, "test_path")?.unwrap_or_default(),
            test_digest: text(row, "test_digest")?,
            allow_test_edits: boolean(row, "allow_test_edits")?,
            status: text(row, "status")?.unwrap_or_default(),
            source,
            stop_requested_at: date(row, "stop_requested_at")?,
            created_at: date(row, "created_at")?,
            updated_at: date(row, "updated_at")?,
            workspace,
        })
    }

    const TASK_COLUMNS: &'static str = "id, nickname, prompt, workspace, paths, test_path, test_digest, allow_test_edits, status, source, stop_requested_at, created_at, updated_at";

    /// `Task::findByReference($reference)`: the reference is trimmed and lowercased, a UUID is
    /// looked up by ID and anything else by nickname.
    pub fn find_task(
        &self,
        reference: &str,
        redaction: &Redaction,
    ) -> Result<Option<Task>, CodedError> {
        let blank = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\0' | '\u{0B}');
        let reference = reference.trim_matches(blank).to_ascii_lowercase();
        let column = if is_uuid(&reference) {
            "id"
        } else {
            "nickname"
        };
        let query = format!(
            "select {} from molly_tasks where {column} = ?1 limit 1",
            Self::TASK_COLUMNS
        );
        let mut statement = self
            .connection
            .prepare(&query)
            .map_err(|error| database_error(&error))?;
        let mut rows = statement
            .query([&reference])
            .map_err(|error| database_error(&error))?;

        match rows.next().map_err(|error| database_error(&error))? {
            Some(row) => Ok(Some(Self::task_from(row, redaction)?)),
            None => Ok(None),
        }
    }

    /// `$task->settingsOverrides()`: `context_snapshot['settings_overrides']` when it is an
    /// array, else an empty array. The `settings` redaction of the cast only replaces values
    /// under secret-named keys, which a run setting never has, so it is not applied here.
    pub fn settings_overrides(&self, task_id: &str) -> Result<Array, CodedError> {
        let snapshot: Option<String> = self
            .connection
            .query_row(
                "select context_snapshot from molly_tasks where id = ?1",
                [task_id],
                |row| row.get(0),
            )
            .map_err(|error| database_error(&error))?;
        let decoded = snapshot.and_then(|text| decode(&text, 512).ok());
        let overrides = match &decoded {
            Some(Php::Array(snapshot)) => snapshot.get(&key_from_str("settings_overrides")),
            _ => None,
        };

        Ok(match overrides {
            Some(Php::Array(overrides)) => overrides.clone(),
            _ => Array::new(),
        })
    }

    /// The tasks whose `workspace` column is exactly `workspace`.
    pub fn tasks_in(
        &self,
        workspace: &str,
        redaction: &Redaction,
    ) -> Result<Vec<Task>, CodedError> {
        let query = format!(
            "select {} from molly_tasks where workspace = ?1",
            Self::TASK_COLUMNS
        );
        let mut statement = self
            .connection
            .prepare(&query)
            .map_err(|error| database_error(&error))?;
        let mut rows = statement
            .query([workspace])
            .map_err(|error| database_error(&error))?;
        let mut tasks = Vec::new();
        while let Some(row) = rows.next().map_err(|error| database_error(&error))? {
            tasks.push(Self::task_from(row, redaction)?);
        }

        Ok(tasks)
    }

    /// `$task->runs`: oldest first, then by ID.
    pub fn runs_of(&self, task_id: &str, redaction: &Redaction) -> Result<Vec<Run>, CodedError> {
        let mut statement = self
            .connection
            .prepare("select id, status, report, workspace, created_at, updated_at from molly_runs where task_id = ?1 order by created_at asc, id asc")
            .map_err(|error| database_error(&error))?;
        let mut rows = statement
            .query([task_id])
            .map_err(|error| database_error(&error))?;
        let mut runs = Vec::new();
        while let Some(row) = rows.next().map_err(|error| database_error(&error))? {
            let workspace = text(row, "workspace")?;
            let report = match json_array(text(row, "report")?.as_deref()) {
                Some(report) => redaction.value(&report, workspace.as_deref())?,
                None => Value::Null,
            };
            runs.push(Run {
                id: text(row, "id")?.unwrap_or_default(),
                status: text(row, "status")?.unwrap_or_default(),
                report,
                created_at: date(row, "created_at")?,
                updated_at: date(row, "updated_at")?,
            });
        }

        Ok(runs)
    }
}

/// `Str::isUuid`.
pub fn is_uuid(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();

    groups.len() == 5
        && groups.iter().zip([8, 4, 4, 4, 12]).all(|(group, width)| {
            group.len() == width && group.bytes().all(|b| b.is_ascii_hexdigit())
        })
}
