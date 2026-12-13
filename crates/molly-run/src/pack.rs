//! The bounded context pack: which files of the repository the model gets to see.

use std::path::Path;

use molly_verify::{git, matches};
use serde_json::{Value, json};

use crate::Task;

/// One item in the bounded context pack, with the reason it was chosen.
#[derive(Debug, Clone)]
pub struct PackItem {
    pub path: String,
    pub reason: String,
    pub content: String,
}

/// Lexical retrieval within the budget: authorized files, then protected test files,
/// then the other files below a `tests/` directory that name a task symbol.
/// `repo` is a checkout of the base, and `copy` has every file that was copied for it.
#[must_use]
pub fn retrieve(
    repo: &Path,
    copy: &Path,
    task: &Task,
    max_tokens: usize,
) -> (Vec<PackItem>, Vec<Value>) {
    let listing = git(repo, &["ls-files"]).unwrap_or_default();

    let files: Vec<(String, Result<String, &'static str>)> = candidates(task, &listing)
        .iter()
        .map(|path| (path.clone(), content(repo, copy, path)))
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

/// The paths worth reading, in order: authorized files, protected test files,
/// then every other file below a `tests/` directory.
fn candidates(task: &Task, listing: &str) -> Vec<String> {
    let mut paths: Vec<String> = task.authorized_files.clone();

    let (protected_tests, rest): (Vec<&str>, Vec<&str>) = listing
        .lines()
        .filter(|line| !task.authorized_files.iter().any(|known| known == *line))
        .partition(|path| is_protected_test(task, path));

    for path in protected_tests {
        paths.push(path.to_owned());
    }

    for path in rest {
        if below_tests(path) {
            paths.push(path.to_owned());
        }
    }

    paths
}

/// True when the path has a directory named `tests`.
fn below_tests(path: &str) -> bool {
    path.starts_with("tests/") || path.contains("/tests/")
}

/// A test file ends with `.rs` or `.php` and is below `tests/` or named `tests.rs`.
/// A fixture or snapshot is no test file, because a large one would push out the tests.
fn is_test_file(path: &str) -> bool {
    (path.ends_with(".rs") || path.ends_with(".php"))
        && (below_tests(path) || path.ends_with("/tests.rs") || path == "tests.rs")
}

/// A protected test file: a test file that a `task.protected` pattern matches.
fn is_protected_test(task: &Task, path: &str) -> bool {
    is_test_file(path) && task.protected.iter().any(|pattern| matches(pattern, path))
}

/// Choose which files fit in the token budget and why each was chosen.
/// A file without content is dropped for the reason that stands in its place.
pub(crate) fn choose(
    task: &Task,
    files: Vec<(String, Result<String, &'static str>)>,
    max_tokens: usize,
) -> (Vec<PackItem>, Vec<Value>) {
    let mut pack = Vec::new();
    let mut dropped = Vec::new();
    let mut used = 0;

    for (path, content) in files {
        let Some(reason) = reason(task, &path, content.as_deref().unwrap_or("")) else {
            continue;
        };

        let content = match content {
            Ok(content) => content,
            Err(reason) => {
                dropped.push(json!({"path": path, "reason": reason}));
                continue;
            }
        };

        // Rough budget: four bytes per token.
        let tokens = content.len().div_ceil(4);

        if used + tokens > max_tokens {
            dropped
                .push(json!({"path": path, "reason": "over max_context_tokens", "tokens": tokens}));
            continue;
        }

        used += tokens;
        pack.push(PackItem {
            path,
            reason,
            content,
        });
    }

    (pack, dropped)
}

/// Why a file belongs in the pack, if at all.
fn reason(task: &Task, path: &str, content: &str) -> Option<String> {
    if task.authorized_files.iter().any(|known| known == path) {
        return Some("authorized file: the only file the patch may change".to_owned());
    }

    if is_protected_test(task, path) {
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
