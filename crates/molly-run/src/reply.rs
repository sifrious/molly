//! What a model's reply is worth to a run, and which files it asks to write.
//!
//! A task with one authorized file gets that file's new contents in a code block, as it always
//! has. A task with two or more gets one block that holds a JSON object, the files envelope:
//!
//! ```json
//! {"summary": "Why", "files": [{"path": "src/a.rs", "content": "..."}]}
//! ```
//!
//! The task decides which of the two a reply is, never the reply itself, so a JSON file that
//! looks like an envelope is not taken for one, and an envelope is never taken for a file.
//! JSON keeps a line of three backticks inside a file from ending the block, because the line
//! breaks of a string are escaped.

use crate::{Task, extract_code};
use serde::Deserialize;
use serde_json::Value;

/// What a model's reply is worth to a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// The request failed, so there is no answer.
    Unavailable,
    /// The answer holds no code block.
    NoCode,
    /// The code block: the new contents of the file, or the files envelope.
    Code(String),
}

impl Reply {
    /// Classify the recorded result of a model request.
    #[must_use]
    pub fn of(result: &Value) -> Self {
        if result["error"].is_string() {
            return Reply::Unavailable;
        }
        let text = result["response"].as_str().unwrap_or("");
        // Only the runner sets this after validating the bounded reply against its frozen base.
        // This flag keeps attempt counts, activity events and accounting honest for raw JSON.
        if let Some(valid) = result["bounded_edit_valid"].as_bool() {
            return if valid {
                Reply::Code(text.to_owned())
            } else {
                Reply::NoCode
            };
        }
        match extract_code(text) {
            Some(code) => Reply::Code(code),
            None => Reply::NoCode,
        }
    }
}

/// One file that a candidate writes: its path from the top of the repository, and all of its
/// new contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEdit {
    pub path: String,
    pub content: String,
}

/// Whether a reply for this task has to be the files envelope. With one authorized file the
/// code block is that file.
#[must_use]
pub fn wants_files(task: &Task) -> bool {
    task.authorized_files.len() > 1
}

/// The files envelope as a model writes it. A key that is not here refuses the reply.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    /// Why the files change. Required, as PHP's `GenerateChanges::validateProposal` requires it.
    summary: String,
    files: Vec<EnvelopeFile>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EnvelopeFile {
    path: String,
    content: String,
}

/// The most bytes that a file of a reply may have, as PHP's `molly.max_file_bytes`. The workflow
/// does not set it yet (`docs/rust/wave1/requests/r3-to-r7.md`).
pub const MAX_FILE_BYTES: usize = 65_536;

/// At most this many characters of a parse error go into a blocker: serde quotes the reply.
const SHOWN_CHARS: usize = 200;

/// The files that the code of a reply writes, in the order the reply names them, each at most
/// [`MAX_FILE_BYTES`]. Says nothing
/// about whether a file may be written: that is [`crate::workspace::Workspace::apply`]'s
/// question, which also refuses a path named twice.
///
/// # Errors
///
/// Returns the blockers of a reply that is not what the task asked for: an envelope that is not
/// JSON, is cut off, has a key it should not have, has no summary, or names no file; and one
/// `file_too_large` for each file over the limit.
pub fn edits(task: &Task, code: &str) -> Result<Vec<FileEdit>, Vec<String>> {
    edits_within(task, code, MAX_FILE_BYTES)
}

/// [`edits`] with another limit for the bytes of one file.
///
/// # Errors
///
/// As [`edits`].
pub fn edits_within(
    task: &Task,
    code: &str,
    max_file_bytes: usize,
) -> Result<Vec<FileEdit>, Vec<String>> {
    let read = read(task, code)?;
    let too_large: Vec<String> = read
        .iter()
        .filter(|edit| edit.content.len() > max_file_bytes)
        .map(|edit| {
            format!(
                "file_too_large: {} ({} bytes, at most {max_file_bytes})",
                crate::workspace::scope::shown(&edit.path),
                edit.content.len()
            )
        })
        .collect();
    if too_large.is_empty() {
        Ok(read)
    } else {
        Err(too_large)
    }
}

fn read(task: &Task, code: &str) -> Result<Vec<FileEdit>, Vec<String>> {
    if !wants_files(task) {
        let path = task.authorized_files.first().cloned().unwrap_or_default();
        return Ok(vec![FileEdit {
            path,
            content: code.to_owned(),
        }]);
    }
    let envelope: Envelope = serde_json::from_str(code.trim()).map_err(|error| {
        let error = error.to_string();
        let error = match error.char_indices().nth(SHOWN_CHARS) {
            None => error,
            Some((end, _)) => format!("{}... ({} bytes)", &error[..end], error.len()),
        };
        vec![format!("reply_not_files_envelope: {error}")]
    })?;
    if envelope.summary.trim().is_empty() {
        return Err(vec![
            "reply_not_files_envelope: summary is empty".to_owned(),
        ]);
    }
    if envelope.files.is_empty() {
        return Err(vec!["reply_names_no_file".to_owned()]);
    }
    Ok(envelope
        .files
        .into_iter()
        .map(|file| FileEdit {
            path: file.path,
            content: file.content,
        })
        .collect())
}
