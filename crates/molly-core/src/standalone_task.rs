//! A saved task without a Laravel database: `<workspace>/.molly/tasks/<name>.json`.
//!
//! `molly-core demo` writes one, and `molly-core bloom-contract` reads it when no application
//! database holds the task. The record keeps the columns of `molly_tasks` that the contract
//! export reads, under the same names.

use molly_settings::CodedError;
use molly_settings::directory::{ensure, molly, replace_file};
use serde::{Deserialize, Serialize};

use crate::task_journal::store::is_uuid;

/// `molly.standalone_task.v1`: one saved task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskRecord {
    pub schema: String,
    pub id: String,
    pub nickname: Option<String>,
    pub prompt: String,
    pub workspace: String,
    pub paths: Vec<String>,
    pub test_path: String,
    pub test_digest: Option<String>,
    pub allow_test_edits: bool,
}

impl TaskRecord {
    pub const SCHEMA: &'static str = "molly.standalone_task.v1";

    /// `$task->reference()`: the name, else the ID.
    pub fn reference(&self) -> &str {
        self.nickname.as_deref().unwrap_or(&self.id)
    }
}

/// `Str::uuid()`: a random version 4 UUID, lowercase.
pub fn new_uuid() -> Result<String, CodedError> {
    let hex = crate::workspace::random_hex(16).map_err(|error| {
        CodedError::new(format!(
            "RANDOM_UNAVAILABLE: Molly could not read random bytes ({error})."
        ))
    })?;
    let mut bytes: Vec<u8> = (0..16)
        .filter_map(|index| u8::from_str_radix(hex.get(index * 2..index * 2 + 2)?, 16).ok())
        .collect();
    bytes.resize(16, 0);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let text: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();

    Ok(format!(
        "{}-{}-{}-{}-{}",
        &text[..8],
        &text[8..12],
        &text[12..16],
        &text[16..20],
        &text[20..]
    ))
}

/// Whether `name` is a task name `Task::validateNickname` accepts, so it is also a safe file name.
fn is_task_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && name.len() <= 64
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !is_uuid(name)
}

/// `.molly/tasks/<name>.json` under `root`, after `Directory::molly`'s checks.
pub fn record_path(root: &str, name: &str) -> Result<String, CodedError> {
    molly(root, &format!("tasks/{name}.json"))
}

fn read(path: &str) -> Result<Option<TaskRecord>, CodedError> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Ok(None);
    };
    let record: TaskRecord = serde_json::from_str(&text).map_err(|error| {
        CodedError::new(format!(
            "TASK_RECORD_INVALID: {path} is not a saved Molly task ({error}). Remove it, then run molly-core demo again."
        ))
    })?;
    if record.schema != TaskRecord::SCHEMA {
        return Err(CodedError::new(format!(
            "TASK_RECORD_INVALID: {path} is not a {} record.",
            TaskRecord::SCHEMA
        )));
    }

    Ok(Some(record))
}

/// `Task::findByReference` over the records in `root`: the reference is trimmed and
/// lowercased, a UUID is matched by ID and anything else by name.
pub fn find(root: &str, reference: &str) -> Result<Option<TaskRecord>, CodedError> {
    let blank = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\0' | '\u{0B}');
    let reference = reference.trim_matches(blank).to_ascii_lowercase();
    if is_task_name(&reference) {
        return read(&record_path(root, &reference)?);
    }
    if !is_uuid(&reference) {
        return Ok(None);
    }

    let folder = molly(root, "tasks")?;
    let Ok(entries) = std::fs::read_dir(&folder) else {
        return Ok(None);
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.strip_suffix(".json").is_some_and(is_task_name))
        .collect();
    names.sort();
    for name in names {
        let path = record_path(root, name.trim_end_matches(".json"))?;
        if let Some(record) = read(&path)? {
            if record.id.eq_ignore_ascii_case(&reference) {
                return Ok(Some(record));
            }
        }
    }

    Ok(None)
}

/// Save `record` under its name, readable by the owner only, in a private `.molly/tasks`.
pub fn save(root: &str, record: &TaskRecord) -> Result<String, CodedError> {
    let name = record.nickname.as_deref().unwrap_or_default();
    if !is_task_name(name) {
        return Err(CodedError::new(
            "TASK_NAME_INVALID: Use 1 to 64 letters, numbers, or hyphens, starting with a letter. UUIDs cannot be task names.",
        ));
    }
    let path = record_path(root, name)?;
    let folder = molly_settings::directory::dirname(&path);
    ensure(&molly_settings::directory::dirname(&folder), 0o700)?;
    ensure(&folder, 0o700)?;
    let mut text = serde_json::to_string_pretty(record)
        .map_err(|error| CodedError::new(format!("TASK_UNWRITABLE: {error}")))?;
    text.push('\n');
    replace_file(&path, text.as_bytes(), "TASK_UNWRITABLE", 0o600, None)?;

    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_uuid_is_version_4() {
        let id = new_uuid().expect("random bytes");
        assert!(is_uuid(&id), "{id}");
        assert_eq!(id.as_bytes()[14], b'4', "{id}");
        assert!(
            matches!(id.as_bytes()[19], b'8' | b'9' | b'a' | b'b'),
            "{id}"
        );
        assert_ne!(id, new_uuid().expect("random bytes"));
    }

    #[test]
    fn task_names_follow_validate_nickname() {
        for good in ["demo-greeting", "a", "a1-b2"] {
            assert!(is_task_name(good), "{good}");
        }
        for bad in [
            "",
            "Demo",
            "1demo",
            "-demo",
            "demo/../x",
            "demo.json",
            &"a".repeat(65),
            "aaaaaaaa-1111-4111-8111-000000000001",
        ] {
            assert!(!is_task_name(bad), "{bad}");
        }
    }
}
