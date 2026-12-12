//! The bounded context pack: which files of the repository the model gets to see.

use std::path::Path;

use molly_verify::git;
use serde_json::{Value, json};

use crate::Task;

/// One item in the bounded context pack, with the reason it was chosen.
#[derive(Debug, Clone)]
pub struct PackItem {
    pub path: String,
    pub reason: String,
    pub content: String,
}

/// Lexical retrieval: authorized files, then tests that name a task symbol, within budget.
#[must_use]
pub fn retrieve(repo: &Path, task: &Task, max_tokens: usize) -> (Vec<PackItem>, Vec<Value>) {
    let listing = git(repo, &["ls-files"]).unwrap_or_default();

    let files: Vec<(String, String)> = candidates(task, &listing)
        .iter()
        .map(|path| {
            let content = std::fs::read_to_string(repo.join(path)).unwrap_or_default();
            (path.clone(), content)
        })
        .collect();

    choose(task, files, max_tokens)
}

/// The paths worth reading, in order: authorized files first, then test files.
fn candidates(task: &Task, listing: &str) -> Vec<String> {
    let mut paths: Vec<String> = task.authorized_files.clone();

    for line in listing.lines() {
        if line.starts_with("tests/")
            && !task.authorized_files.iter().any(|known| known == line)
        {
            paths.push(line.to_owned());
        }
    }

    paths
}

/// Choose which files fit in the token budget and why each was chosen.
pub(crate) fn choose(
    task: &Task,
    files: Vec<(String, String)>,
    max_tokens: usize,
) -> (Vec<PackItem>, Vec<Value>) {
    let mut pack = Vec::new();
    let mut dropped = Vec::new();
    let mut used = 0;

    for (path, content) in files {
        let Some(reason) = reason(task, &path, &content) else {
            continue;
        };

        // Rough budget: four bytes per token.
        let tokens = content.len().div_ceil(4);

        if used + tokens > max_tokens {
            dropped.push(json!({"path": path, "reason": "over max_context_tokens", "tokens": tokens}));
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

    for symbol in task.symbols.iter() {
        if content.contains(symbol.as_str()) {
            return Some(format!("protected test that references `{symbol}`"));
        }
    }

    None
}

#[cfg(test)]
mod tests;
