//! The bounded context pack: which files of the repository the model gets to see.

use std::path::Path;

use molly_verify::has_to_run;
use serde_json::{Value, json};

use crate::Task;
use crate::reference::{Lines, Reference};

/// One item in the bounded context pack, with the reason it was chosen.
#[derive(Debug, Clone)]
pub struct PackItem {
    pub path: String,
    /// Which lines of the file these are. `None` stands for the whole file.
    pub lines: Option<Lines>,
    pub reason: String,
    pub content: String,
}

/// Lexical retrieval within the budget: authorized files, then the references of the task,
/// then protected test files, then the other files below a `tests/` directory that name a task symbol.
/// `repo` is a checkout of the base, `copy` has every file that was copied for it, and `base`
/// has the names of the files in the base.
#[must_use]
pub fn retrieve(
    repo: &Path,
    copy: &Path,
    base: &[String],
    task: &Task,
    max_tokens: usize,
) -> (Vec<PackItem>, Vec<Value>) {
    let files: Vec<(Reference, Result<String, String>)> = candidates(task, base)
        .into_iter()
        .map(|file| {
            let text = if task.references.contains(&file)
                && !base.iter().any(|known| known == &file.path)
            {
                Err("not in the frozen base".to_owned())
            } else {
                content(repo, copy, &file.path)
                    .map_err(|error| error.to_owned())
                    .and_then(|text| file.excerpt(text))
            };
            (file, text)
        })
        .collect();

    choose(task, files, max_tokens)
}

/// The text of a file in the checkout, or the reason why the model does not get it.
fn content(repo: &Path, copy: &Path, path: &str) -> Result<String, &'static str> {
    match std::fs::read_to_string(repo.join(path)) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if copy.join(path).exists() {
                Err("left out by .gitignore")
            } else {
                // The model can create an authorized file, so it starts with an empty one.
                Ok(String::new())
            }
        }
        Err(_) => Err("not valid text"),
    }
}

/// The paths worth reading, in order: authorized files, then the references of the task as it
/// lists them, then the protected test files of the base, then every other file below a
/// `tests/` directory. A file of the base is left out when the same entry, the whole file, is in
/// the list already, so a whole test that is a reference comes once at the place of the reference
/// and a test of which only some lines are a reference still comes as a whole test too.
fn candidates(task: &Task, base: &[String]) -> Vec<Reference> {
    let mut paths: Vec<Reference> = task
        .authorized_files
        .iter()
        .map(|path| Reference {
            path: path.clone(),
            lines: None,
        })
        .collect();

    for reference in task.references.iter() {
        paths.push(reference.clone());
    }

    let (protected_tests, rest): (Vec<&str>, Vec<&str>) = base
        .iter()
        .map(String::as_str)
        .filter(|line| {
            !paths
                .iter()
                .any(|known| known.path == *line && known.lines.is_none())
        })
        .partition(|path| is_protected_test(task, path));

    for path in protected_tests {
        paths.push(Reference {
            path: path.to_owned(),
            lines: None,
        });
    }

    for path in rest {
        if below_tests(path) {
            paths.push(Reference {
                path: path.to_owned(),
                lines: None,
            });
        }
    }

    paths
}

/// True when the path has a directory named `tests`.
fn below_tests(path: &str) -> bool {
    path.starts_with("tests/") || path.contains("/tests/")
}

/// A protected file whose tests have to run. The model sees these tests before all others.
fn is_protected_test(task: &Task, path: &str) -> bool {
    has_to_run(&task.protected, task.required_tests.as_deref(), path)
}

/// Choose which files fit in the token budget and why each was chosen.
/// A file without content is dropped for the reason that stands in its place.
pub(crate) fn choose(
    task: &Task,
    files: Vec<(Reference, Result<String, String>)>,
    max_tokens: usize,
) -> (Vec<PackItem>, Vec<Value>) {
    let mut pack = Vec::new();
    let mut dropped = Vec::new();
    let mut used = 0;

    for (file, content) in files {
        let Some(reason) = reason(task, &file, content.as_deref().unwrap_or("")) else {
            continue;
        };

        let content = match content {
            Ok(content) => content,
            Err(reason) => {
                dropped.push(left_out(&file, &reason));
                continue;
            }
        };

        // Rough budget: four bytes per token.
        let tokens = content.len().div_ceil(4);

        if used + tokens > max_tokens {
            dropped.push(too_large(task, &file, tokens, used));
            continue;
        }

        used += tokens;
        pack.push(PackItem {
            path: file.path,
            lines: file.lines,
            reason,
            content,
        });
    }

    (pack, dropped)
}

/// What `dropped` says about a file that is missing or too large.
fn left_out(file: &Reference, reason: &str) -> Value {
    let mut entry = serde_json::Map::new();
    entry.insert("path".to_owned(), Value::String(file.path.clone()));
    if let Some(lines) = file.lines {
        entry.insert("lines".to_owned(), Value::String(lines.to_string()));
    }
    entry.insert("reason".to_owned(), Value::String(reason.to_owned()));
    Value::Object(entry)
}

/// What `dropped` says about a file that does not fit. A run without one of its references cannot
/// go on, so that entry also says how much was used before it.
fn too_large(task: &Task, file: &Reference, tokens: usize, used: usize) -> Value {
    let mut entry = left_out(file, "over max_context_tokens");
    if let Value::Object(map) = &mut entry {
        map.insert("tokens".to_owned(), Value::from(tokens));
        if task.references.contains(file) {
            map.insert("used".to_owned(), Value::from(used));
        }
    }
    entry
}

/// Why a file belongs in the pack, if at all.
fn reason(task: &Task, file: &Reference, content: &str) -> Option<String> {
    if task
        .authorized_files
        .iter()
        .any(|known| known == &file.path)
    {
        return Some("authorized file: the only file the patch may change".to_owned());
    }

    if task.references.contains(file) {
        return Some("reference: the task names it".to_owned());
    }

    if is_protected_test(task, &file.path) {
        return Some("protected test file".to_owned());
    }

    for symbol in task.symbols.iter() {
        if content.contains(symbol.as_str()) {
            return Some(format!("file below tests/ that mentions `{symbol}`"));
        }
    }

    None
}

/// The protected test files among the files that the model does not get.
pub(crate) fn unseen_tests<'a>(task: &Task, dropped: &'a [Value]) -> Vec<&'a str> {
    dropped
        .iter()
        .filter_map(|entry| entry["path"].as_str())
        .filter(|path| is_protected_test(task, path))
        .collect()
}

#[cfg(test)]
mod tests;
