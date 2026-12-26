//! The bounded context pack: which files of the repository the model gets to see.

use std::path::Path;

use molly_knowledge::evidence::EvidencePack;
use molly_verify::has_to_run;
use serde_json::{Value, json};

use crate::Task;
use crate::reference::{Lines, Reference};

pub mod tier_zero;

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
    let mut files: Vec<(Reference, Result<String, String>)> = candidates(task, base)
        .into_iter()
        .map(|file| {
            let text = if task.references.contains(&file) && !base.contains(&file.path) {
                Err("not in the frozen base".to_owned())
            } else {
                content(repo, copy, &file.path)
                    .map_err(str::to_owned)
                    .and_then(|text| file.excerpt(text))
            };
            (file, text)
        })
        .collect();

    // Rank the non-protected below_tests files (the suffix of `files` in tier order) by
    // descending count of distinct task symbols found in the file content, breaking ties by
    // the original base order (stable sort). Files that match no symbol are removed before
    // the max_tokens budget is applied.
    if let Some(start) = files.iter().position(|(file, _)| {
        below_tests(&file.path)
            && !is_protected_test(task, &file.path)
            && !task.authorized_files.contains(&file.path)
            && !task.references.contains(file)
    }) {
        let mut rankable = files.split_off(start);
        rankable.sort_by(|a, b| {
            let count_a = symbol_match_count(task, &a.1);
            let count_b = symbol_match_count(task, &b.1);
            count_b.cmp(&count_a)
        });
        rankable.retain(|(_, content)| symbol_match_count(task, content) > 0);
        files.extend(rankable);
    }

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

/// What is worth reading, in order: authorized files, the references of the task, protected test
/// files, then every other file below a `tests/` directory. The model gets a whole file once. A
/// test of which only some lines are a reference still comes as a whole file too.
fn candidates(task: &Task, base: &[String]) -> Vec<Reference> {
    let whole = |path: &String| Reference {
        path: path.clone(),
        lines: None,
    };
    let mut files: Vec<Reference> = task.authorized_files.iter().map(whole).collect();
    files.extend(task.references.iter().cloned());

    let (protected_tests, rest): (Vec<Reference>, Vec<Reference>) = base
        .iter()
        .map(whole)
        .filter(|file| !files.contains(file))
        .partition(|file| is_protected_test(task, &file.path));

    files.extend(protected_tests);
    files.extend(rest.into_iter().filter(|file| below_tests(&file.path)));
    files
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
    let mut used: usize = 0;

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

        if used.saturating_add(tokens) > max_tokens {
            dropped.push(too_large(task, &file, tokens, used));
            continue;
        }

        used = used.saturating_add(tokens);
        pack.push(PackItem {
            path: file.path,
            lines: file.lines,
            reason,
            content,
        });
    }

    (pack, dropped)
}

/// What `dropped` says about a file that the model does not get.
fn left_out(file: &Reference, reason: &str) -> Value {
    let mut entry = json!({"path": file.path});
    if let Some(lines) = file.lines {
        entry["lines"] = json!(lines.to_string());
    }
    entry["reason"] = json!(reason);
    entry
}

/// What `dropped` says about a file that does not fit. A run without one of its references cannot
/// go on, so that entry also says how much was used before it.
fn too_large(task: &Task, file: &Reference, tokens: usize, used: usize) -> Value {
    let mut entry = left_out(file, "over max_context_tokens");
    entry["tokens"] = json!(tokens);
    if task.references.contains(file) {
        entry["used"] = json!(used);
    }
    entry
}

/// Why a file belongs in the pack, if at all.
fn reason(task: &Task, file: &Reference, content: &str) -> Option<String> {
    if task.authorized_files.contains(&file.path) {
        return Some("authorized file: the only file the patch may change".to_owned());
    }

    if task.references.contains(file) {
        return Some("reference: the task names it".to_owned());
    }

    if is_protected_test(task, &file.path) {
        return Some("protected test file".to_owned());
    }

    if !below_tests(&file.path) {
        return None;
    }

    let matched = matched_symbols(task, content);
    if matched.is_empty() {
        return None;
    }

    if matched.len() == 1 {
        return Some(format!("file below tests/ that mentions `{}`", matched[0]));
    }

    let cited = matched
        .iter()
        .map(|symbol| format!("`{symbol}`"))
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!("file below tests/ that mentions {cited}"))
}

/// The distinct task symbols mentioned in `content`, in `task.symbols` order.
fn matched_symbols<'t>(task: &'t Task, content: &str) -> Vec<&'t str> {
    let mut matched: Vec<&'t str> = Vec::new();
    for symbol in &task.symbols {
        let s = symbol.as_str();
        if content.contains(s) && !matched.contains(&s) {
            matched.push(s);
        }
    }
    matched
}

/// The number of distinct task symbols found in the file content.
fn symbol_match_count(task: &Task, content: &Result<String, String>) -> usize {
    match content {
        Ok(text) => matched_symbols(task, text).len(),
        Err(_) => 0,
    }
}

/// The protected test files among the files that the model does not get.
pub(crate) fn unseen_tests<'a>(task: &Task, dropped: &'a [Value]) -> Vec<&'a str> {
    dropped
        .iter()
        .filter_map(|entry| entry["path"].as_str())
        .filter(|path| is_protected_test(task, path))
        .collect()
}

/// Derive the single `PackItem` compatibility projection from a canonical frozen
/// [`EvidencePack`] and the frozen base checkout.
///
/// Retains authorized target full text (required for full-file replacement / `new_contents()`)
/// and explicit task references within `max_tokens`, and projects three-graph omissions into
/// `dropped` without running a competing retrieval engine.
/// Load and choose the compatibility `PackItem` projection (authorized targets + explicit
/// references) from the frozen base checkout.
#[must_use]
pub(crate) fn project_base_files(
    repo: &Path,
    copy: &Path,
    base: &[String],
    task: &Task,
    max_tokens: usize,
) -> (Vec<PackItem>, Vec<Value>) {
    let whole = |path: &String| Reference {
        path: path.clone(),
        lines: None,
    };
    let mut files: Vec<Reference> = task.authorized_files.iter().map(whole).collect();
    files.extend(task.references.iter().cloned());

    let loaded = files
        .into_iter()
        .map(|file| {
            let text = if task.references.contains(&file) && !base.contains(&file.path) {
                Err("not in the frozen base".to_owned())
            } else {
                content(repo, copy, &file.path)
                    .map_err(str::to_owned)
                    .and_then(|text| file.excerpt(text))
            };
            (file, text)
        })
        .collect();

    choose(task, loaded, max_tokens)
}

#[must_use]
pub(crate) fn project_from_evidence_pack(
    repo: &Path,
    copy: &Path,
    base: &[String],
    task: &Task,
    evidence: &EvidencePack,
    max_tokens: usize,
) -> (Vec<PackItem>, Vec<Value>) {
    let (pack, mut dropped) = project_base_files(repo, copy, base, task, max_tokens);
    for omission in &evidence.omissions {
        dropped.push(json!({
            "id": omission.id,
            "namespace": omission.namespace.as_str(),
            "path": omission.referent,
            "reason": omission.reason,
            "tokens": omission.estimated_tokens,
        }));
    }
    (pack, dropped)
}

#[cfg(test)]
mod tests;
