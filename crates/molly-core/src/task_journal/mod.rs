//! `molly-core journal [task] [--project] [--workspace <dir>] [--database <sqlite>] [--json]`:
//! what `php artisan molly:journal` writes and prints (MME-9514).
//!
//! The saved tasks and runs are read from the application's SQLite database, which is opened
//! read-only. The journal files are written under `<workspace>/.molly`. Dates are UTC, as in an
//! application whose `app.timezone` is its default.

mod digest;
mod export;
mod lifecycle;
pub(crate) mod redaction;
pub(crate) mod store;
mod time;

use std::path::{Path, PathBuf};

use molly_settings::CodedError;
use serde_json::{Map, Value};

use crate::command_options::parse;
use crate::command_output::{encode, notes, report_failure};
use export::Exporter;
use redaction::Redaction;
use store::Store;

/// `$value[$key] ?? null` when it is a string.
pub fn at_text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    molly_settings::at(value, key).and_then(Value::as_str)
}

/// `(new Workspace($path))->path`: the real path of an existing directory.
pub fn workspace_root(path: &str) -> Result<String, CodedError> {
    match molly_settings::directory::realpath(path) {
        Some(resolved) if Path::new(&resolved).is_dir() => Ok(resolved),
        _ => Err(CodedError::new(format!(
            "WORKSPACE_INVALID: {path}{}. Choose an existing project directory.",
            if Path::new(path).exists() {
                " is not a directory"
            } else {
                " does not exist"
            }
        ))),
    }
}

fn absolute(base: &Path, path: &str) -> PathBuf {
    let path = PathBuf::from(path);
    if path.is_absolute() {
        path
    } else {
        base.join(path)
    }
}

/// The database `--database` names, else `DB_DATABASE`, else `<workspace>/database/database.sqlite`
/// when that file exists.
pub(crate) fn find_database(option: Option<&str>, workspace: &Path) -> Option<String> {
    let current = std::env::current_dir().unwrap_or_else(|_| workspace.to_path_buf());

    option
        .filter(|path| !path.is_empty())
        .map(|path| absolute(&current, path))
        .or_else(|| {
            std::env::var("DB_DATABASE")
                .ok()
                .filter(|path| !path.is_empty() && path != ":memory:")
                .map(|path| absolute(workspace, &path))
        })
        .or_else(|| {
            let fallback = workspace.join("database/database.sqlite");
            fallback.is_file().then_some(fallback)
        })
        .map(|path| path.to_string_lossy().into_owned())
}

/// [`find_database`], which the journal needs.
fn database_path(option: Option<&str>, workspace: &Path) -> Result<String, CodedError> {
    find_database(option, workspace).ok_or_else(|| {
        CodedError::new(
            "DATABASE_UNAVAILABLE: Molly found no SQLite database. Pass --database with the application's SQLite file.",
        )
    })
}

/// One command's result: the JSON document, and the notes the human output shows.
struct Success {
    document: Value,
    notes: Vec<String>,
}

/// A failure, with the document `--json` prints when it is not the usual error document.
struct Failed {
    error: CodedError,
    document: Option<Value>,
}

impl From<CodedError> for Failed {
    fn from(error: CodedError) -> Self {
        Self {
            error,
            document: None,
        }
    }
}

/// `molly-core journal`. The `Ok` pair is stdout and the exit code.
pub fn run(args: &[&str]) -> Result<(String, u8), String> {
    let parsed = parse(args, &["workspace", "database"], &["project", "json"], 1)?;
    let json = parsed.flag("json");
    let task_argument = parsed.positional.first().cloned().unwrap_or_default();
    let current = std::env::current_dir()
        .map_err(|error| format!("Cannot read the working directory: {error}"))?;
    let workspace = parsed
        .value("workspace")
        .filter(|path| !path.is_empty())
        .map_or_else(|| current.to_string_lossy().into_owned(), str::to_owned);

    let outcome = execute(
        &task_argument,
        parsed.flag("project"),
        &workspace,
        parsed.value("database"),
    );

    Ok(match outcome {
        Ok(success) if json => (encode(&success.document), 0),
        Ok(success) => {
            let text = notes(&success.notes);

            (text.strip_suffix('\n').unwrap_or(&text).to_owned(), 0)
        }
        Err(failed) => {
            let document = failed
                .document
                .unwrap_or_else(|| failure_document(&task_argument, &failed.error.0));

            report_failure(&failed.error.0, Some(document), json)
        }
    })
}

fn failure_document(task: &str, message: &str) -> Value {
    let mut map = Map::new();
    map.insert("task".to_owned(), Value::String(task.to_owned()));
    map.insert("status".to_owned(), Value::String("error".to_owned()));
    map.insert("error".to_owned(), Value::String(message.to_owned()));

    Value::Object(map)
}

/// `MollyJournalCommand::handle` up to the printing.
fn execute(
    reference: &str,
    project: bool,
    workspace: &str,
    database: Option<&str>,
) -> Result<Success, Failed> {
    if !project && reference.is_empty() {
        return Err(CodedError::new(
            "TASK_REQUIRED: Name a task to export its journal, or pass --project to refresh the workspace journal and glossary.",
        )
        .into());
    }

    let store = Store::open(&database_path(database, Path::new(workspace))?)?;
    let redaction = Redaction::new();
    let exporter = Exporter {
        store: &store,
        redaction: &redaction,
    };

    if !project {
        let journal = exporter.handle(reference)?;
        let mut document = Map::new();
        document.insert("path".to_owned(), Value::String(journal.path.clone()));
        document.insert("task_id".to_owned(), Value::String(journal.task_id));
        document.insert(
            "attempt_count".to_owned(),
            Value::from(journal.attempt_count),
        );

        return Ok(Success {
            document: Value::Object(document),
            notes: vec![
                format!("Journal saved: {}", journal.path),
                format!(
                    "{} saved {}",
                    journal.attempt_count,
                    if journal.attempt_count == 1 {
                        "attempt."
                    } else {
                        "attempts."
                    }
                ),
            ],
        });
    }

    let mut result = Map::new();
    let mut messages = Vec::new();
    let written = if reference.is_empty() {
        result.insert("task_id".to_owned(), Value::Null);
        exporter.write_project(workspace)
    } else {
        let task = exporter.find_task(reference)?;
        // With a task, --project also writes the task journal that `molly:journal TASK` writes.
        let journal = exporter.handle(&task.id)?;
        result.insert("task_id".to_owned(), Value::String(task.id.clone()));
        result.insert("path".to_owned(), Value::String(journal.path.clone()));
        result.insert(
            "attempt_count".to_owned(),
            Value::from(journal.attempt_count),
        );
        messages.push(format!("Journal saved: {}", journal.path));
        exporter.write_project(&task.workspace)
    };
    result.extend(written);

    let text = |key: &str| {
        result
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    if text("status") != "written" {
        // Keep the documented journal status keys on stdout; the code goes to stderr.
        return Err(Failed {
            error: CodedError(text("reason")),
            document: Some(Value::Object(result)),
        });
    }
    messages.push(format!("Project journal saved: {}", text("journal_path")));
    messages.push(format!("Project glossary saved: {}", text("glossary_path")));

    Ok(Success {
        document: Value::Object(result),
        notes: messages,
    })
}
