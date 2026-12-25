//! Project decisions: `src/Actions/RecordProjectDecision.php`, a Markdown file in the
//! workspace's `docs/decisions/` that the project commits.
//!
//! [`render`] gives the file name and bytes PHP writes (`resources/parity/gate`). A title with
//! a byte outside ASCII is refused: PHP's slug transliterates it with `Str::ascii`, a table
//! this port does not carry, and a guessed slug would name a different file.

use std::path::{Path, PathBuf};

use regex::Regex;

/// Why a decision could not be recorded. The text starts with the PHP code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionError(pub String);

impl std::fmt::Display for DecisionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

fn invalid(reason: &str) -> DecisionError {
    DecisionError(format!("DECISION_INVALID: {reason}"))
}

/// `RecordProjectDecision::plain`: control characters to spaces, trimmed, at most `max` bytes.
pub fn plain(value: &str, max: usize) -> Result<String, DecisionError> {
    let replaced: String = value
        .chars()
        .map(|c| if c <= '\x1f' || c == '\x7f' { ' ' } else { c })
        .collect();
    let text = replaced
        .trim_matches([' ', '\t', '\n', '\r', '\0', '\x0b'])
        .to_owned();
    if text.len() > max {
        return Err(invalid(
            "Keep the title and decision within the documented length.",
        ));
    }
    Ok(text)
}

/// `Str::slug` for an ASCII title.
pub fn slug(title: &str) -> Result<String, DecisionError> {
    if !title.is_ascii() {
        return Err(invalid(
            "Write the title in ASCII; Molly does not transliterate other characters.",
        ));
    }
    let text = Regex::new("_+")
        .expect("pattern compiles")
        .replace_all(title, "-");
    let text = text.replace('@', "-at-").to_ascii_lowercase();
    let text = Regex::new(r"[^-a-z0-9\s]+")
        .expect("pattern compiles")
        .replace_all(&text, "");
    let text = Regex::new(r"[-\s]+")
        .expect("pattern compiles")
        .replace_all(&text, "-");
    Ok(text.trim_matches('-').to_owned())
}

/// The file below the workspace and its bytes, for a title, decision, optional task and date.
pub fn render(
    title: &str,
    body: &str,
    task: Option<&str>,
    date: &str,
) -> Result<(String, String, String), DecisionError> {
    let heading = plain(title, 120)?;
    let reason = plain(body, 4096)?;
    if heading.is_empty() || reason.is_empty() {
        return Err(invalid("Provide a title and a decision in plain text."));
    }
    let slug = slug(&heading)?;
    if slug.is_empty() {
        return Err(invalid("The title needs at least one letter or number."));
    }
    let mut lines = vec![
        format!("# {heading}"),
        String::new(),
        format!("Date: {date}"),
        "Status: accepted".to_owned(),
    ];
    if let Some(task) = task.filter(|task| {
        !task
            .trim_matches([' ', '\t', '\n', '\r', '\0', '\x0b'])
            .is_empty()
    }) {
        lines.push(format!("Task: {}", plain(task, 100)?));
    }
    lines.push(String::new());
    lines.push(reason);
    lines.push(String::new());
    lines.push("This record is project memory. It does not start an agent, change verifier policy, or open a pull request.".to_owned());
    lines.push(String::new());
    Ok((
        format!("docs/decisions/{date}-{slug}.md"),
        heading,
        lines.join("\n"),
    ))
}

/// Write the file as `RecordProjectDecision::handle` does: the same bytes again is no change,
/// other bytes under the same name are refused, and a link in its place is refused. Also
/// refuses a symbolic link on the way to it, which the PHP does not check.
pub(crate) fn write(
    workspace: &Path,
    file: &str,
    markdown: &str,
) -> Result<(PathBuf, bool), DecisionError> {
    let directory = workspace.join("docs").join("decisions");
    for part in [workspace.join("docs"), directory.clone()] {
        if std::fs::symlink_metadata(&part).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(DecisionError(
                "DECISION_PATH_INVALID: docs/decisions must not pass through a symbolic link."
                    .to_owned(),
            ));
        }
    }
    std::fs::create_dir_all(&directory).map_err(|error| {
        DecisionError(format!(
            "DECISION_UNWRITABLE: Molly could not create docs/decisions ({error})."
        ))
    })?;
    let path = workspace.join(file);
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_file() => {
            return Err(DecisionError(
                "DECISION_PATH_INVALID: The decision file must be a regular file.".to_owned(),
            ));
        }
        Ok(_) => {
            let existing = std::fs::read(&path).unwrap_or_default();
            if existing == markdown.as_bytes() {
                return Ok((path, false));
            }
            return Err(DecisionError(
                "DECISION_EXISTS: A different decision already uses that title for today."
                    .to_owned(),
            ));
        }
        Err(_) => {}
    }
    std::fs::write(&path, markdown).map_err(|_| {
        DecisionError("DECISION_UNWRITABLE: Molly could not write the decision file.".to_owned())
    })?;
    Ok((path, true))
}
