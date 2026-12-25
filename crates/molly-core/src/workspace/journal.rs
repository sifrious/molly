//! `journal.jsonl`: one JSON object per line for each lifecycle event, appended and never
//! rewritten. Every event is redacted before it is written.

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead as _, BufReader, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use molly_redaction::Redactor;
use serde_json::{Map, Value, json};

use super::now_ms;

pub struct Journal {
    file: Mutex<File>,
    redactor: Redactor,
    authority: String,
}

impl Journal {
    pub fn open(path: &Path, redactor: Redactor, authority: &str) -> io::Result<Self> {
        Ok(Self {
            file: Mutex::new(open_append(path)?),
            redactor,
            authority: authority.to_owned(),
        })
    }

    /// Append one event. `fields` is an object; `at_ms`, `event` and `authority` are added.
    pub fn record(&self, event: &str, fields: Value) {
        let line = line(&self.redactor, event, Some(&self.authority), fields);
        let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        if let Err(error) = file.write_all(line.as_bytes()) {
            eprintln!("molly-core workspace: cannot append to the journal: {error}");
        }
    }
}

/// Append one event without an authority, as a client does when it finds none alive.
pub fn append_without_authority(path: &Path, event: &str, fields: Value) -> io::Result<()> {
    let line = line(&Redactor::of_process(), event, None, fields);
    open_append(path)?.write_all(line.as_bytes())
}

/// The events of the journal, oldest first. With `session`, only the events of that session.
pub fn read(path: &Path, session: Option<&str>) -> io::Result<Vec<Value>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut events = Vec::new();
    for line in BufReader::new(file).lines() {
        let Ok(event) = serde_json::from_str::<Value>(&line?) else {
            continue;
        };
        if session.is_none_or(|name| event["session"] == name) {
            events.push(event);
        }
    }
    Ok(events)
}

pub fn journal_path(state: &Path) -> PathBuf {
    state.join("journal.jsonl")
}

fn line(redactor: &Redactor, event: &str, authority: Option<&str>, fields: Value) -> String {
    let mut object = Map::new();
    object.insert("at_ms".to_owned(), json!(now_ms()));
    object.insert("event".to_owned(), json!(event));
    object.insert("authority".to_owned(), json!(authority));
    if let Value::Object(fields) = fields {
        object.extend(fields);
    }
    let mut line = redactor.value(&Value::Object(object)).to_string();
    line.push('\n');
    line
}

fn open_append(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)
}
