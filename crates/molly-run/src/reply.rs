//! What a model's reply is worth to a run, and which files it asks to write.
//!
//! By default a reply is one block that holds a JSON object of exact edits (`molly.edits.v1`):
//!
//! ```json
//! {"edits": [{"path": "src/a.rs", "find": "a - b", "replace": "a + b"}],
//!  "new_files": [{"path": "src/new.rs", "content": "..."}]}
//! ```
//!
//! `find` has to occur exactly once in the file as the base has it, after the edits before it.
//! `new_files` holds whole contents, and only for a file that the base does not have: a file
//! that exists is never replaced whole. [`edits_on`] applies the edits to the base and refuses
//! a missing, ambiguous or whole-file anchor.
//!
//! A task with `"bounded_edit": false` keeps the replies from before that default. With one
//! authorized file the code block is that file's new contents. With two or more it holds a JSON
//! object, the files envelope:
//!
//! ```json
//! {"summary": "Why", "files": [{"path": "src/a.rs", "content": "..."}]}
//! ```
//!
//! The task decides which of these a reply is, never the reply itself, so a JSON file that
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
        // An answer that stayed cut off at its token limit is never code, whatever its text
        // holds. The run ends with its own blocker (`next::OUTPUT_TRUNCATED`).
        if result["output_truncated"] == true {
            return Reply::NoCode;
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

/// Whether the code block of a reply is JSON: the exact edits or the files envelope.
#[must_use]
pub fn wants_json(task: &Task) -> bool {
    task.bounded_edit.exact() || wants_files(task)
}

/// The exact edits as a model writes them. A key that is not here refuses the reply.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExactEdits {
    /// Why the files change. A reply may leave it out.
    #[serde(default)]
    #[allow(dead_code)]
    summary: Option<String>,
    #[serde(default)]
    edits: Vec<crate::pack::tier_zero::LiteralEdit>,
    #[serde(default)]
    new_files: Vec<EnvelopeFile>,
}

/// An edit whose `find` is the whole of a file longer than this many lines is a whole-file
/// replacement, and is refused.
const WHOLE_FILE_ANCHOR_LINES: usize = 8;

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

/// The files that the code of a whole-file reply writes (a task with `"bounded_edit": false`, or
/// the candidate of a pinned edit), in the order the reply names them, each at most
/// [`MAX_FILE_BYTES`]. [`edits_on`] reads a reply in the format its task asks for. Says nothing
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
    within(read(task, code)?, max_file_bytes)
}

/// `read`, when no file of it is over the limit.
fn within(read: Vec<FileEdit>, max_file_bytes: usize) -> Result<Vec<FileEdit>, Vec<String>> {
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

/// The files that the code of a reply writes, as [`edits_within`], for a reply in the format the
/// task asks for. `base` gives the bytes of a file at the base of the run, and `None` for a file
/// that the base does not have. Exact edits are applied to those bytes. `base` is asked only
/// about the authorized files, so an edit to any other path reads nothing and the scope check
/// that follows names the reason.
///
/// # Errors
///
/// As [`edits_within`], and for exact edits: `reply_not_edits` for a block that is not the JSON
/// object, `reply_names_no_edit`, `edit_anchor_empty`, `edit_anchor_missing`,
/// `edit_anchor_ambiguous`, `edit_no_change`, `edit_target_missing`, `edit_target_not_text`,
/// and `full_file_replacement` for whole contents of a file that exists.
pub fn edits_on(
    task: &Task,
    code: &str,
    max_file_bytes: usize,
    base: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<Vec<FileEdit>, Vec<String>> {
    if !task.bounded_edit.exact() {
        return edits_within(task, code, max_file_bytes);
    }
    within(exact(task, code, base)?, max_file_bytes)
}

/// Apply the exact edits of `code` to the base.
fn exact(
    task: &Task,
    code: &str,
    base: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<Vec<FileEdit>, Vec<String>> {
    use crate::workspace::scope::shown;
    let reply: ExactEdits = serde_json::from_str(code.trim())
        .map_err(|error| vec![format!("reply_not_edits: {}", cut(&error.to_string()))])?;
    if reply.edits.is_empty() && reply.new_files.is_empty() {
        return Err(vec!["reply_names_no_edit".to_owned()]);
    }
    let authorized = |path: &str| task.authorized_files.iter().any(|file| file == path);
    // The text of a file at the base, `None` when the base has no such file.
    let text = |path: &str| -> Result<Option<String>, String> {
        match base(path) {
            None => Ok(None),
            Some(bytes) => String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| format!("edit_target_not_text: {}", shown(path))),
        }
    };
    let mut blockers = Vec::new();
    // Each file in the order the reply names it first, with its text after the edits so far.
    let mut files: Vec<FileEdit> = Vec::new();
    for (index, edit) in reply.edits.iter().enumerate() {
        let number = index + 1;
        let at = match files.iter().position(|file| file.path == edit.path) {
            Some(at) => at,
            None => {
                // A path outside the task is not read. It stays in the list with no contents,
                // and the scope check refuses it by name.
                let content = if authorized(&edit.path) {
                    match text(&edit.path) {
                        Ok(Some(content)) => content,
                        Ok(None) => {
                            blockers.push(format!(
                                "edit_target_missing: {} does not exist; give its contents in new_files",
                                shown(&edit.path)
                            ));
                            continue;
                        }
                        Err(blocker) => {
                            blockers.push(blocker);
                            continue;
                        }
                    }
                } else {
                    files.push(FileEdit {
                        path: edit.path.clone(),
                        content: String::new(),
                    });
                    continue;
                };
                files.push(FileEdit {
                    path: edit.path.clone(),
                    content,
                });
                files.len() - 1
            }
        };
        if !authorized(&edit.path) {
            continue;
        }
        let file = &mut files[at];
        let place = format!("{} (edit {number})", shown(&edit.path));
        if edit.find.is_empty() {
            blockers.push(format!("edit_anchor_empty: {place}"));
        } else if edit.find == edit.replace {
            blockers.push(format!("edit_no_change: {place}"));
        } else if edit.find.trim() == file.content.trim()
            && file.content.lines().count() > WHOLE_FILE_ANCHOR_LINES
        {
            blockers.push(format!(
                "full_file_replacement: {place} finds the whole file; change only the lines that differ"
            ));
        } else {
            match crate::pack::tier_zero::occurrences(&file.content, &edit.find) {
                0 => blockers.push(format!(
                    "edit_anchor_missing: {place}; find must be copied exactly from the file"
                )),
                1 => file.content = file.content.replacen(edit.find.as_str(), &edit.replace, 1),
                _ => blockers.push(format!(
                    "edit_anchor_ambiguous: {place}; find occurs more than once, so copy more of the lines around it"
                )),
            }
        }
    }
    for new in reply.new_files {
        if authorized(&new.path) {
            match text(&new.path) {
                // A file that exists and holds nothing has no text to find.
                Ok(Some(existing)) if !existing.trim().is_empty() => {
                    blockers.push(format!(
                        "full_file_replacement: {} exists; change it with edits",
                        shown(&new.path)
                    ));
                    continue;
                }
                Ok(_) => {}
                Err(blocker) => {
                    blockers.push(blocker);
                    continue;
                }
            }
        }
        // A path named twice stays twice, and the workspace refuses it.
        files.push(FileEdit {
            path: new.path,
            content: new.content,
        });
    }
    blockers.dedup();
    if blockers.is_empty() {
        Ok(files)
    } else {
        Err(blockers)
    }
}

/// At most [`SHOWN_CHARS`] characters of a parse error.
fn cut(error: &str) -> String {
    match error.char_indices().nth(SHOWN_CHARS) {
        None => error.to_owned(),
        Some((end, _)) => format!("{}... ({} bytes)", &error[..end], error.len()),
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
        vec![format!(
            "reply_not_files_envelope: {}",
            cut(&error.to_string())
        )]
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
