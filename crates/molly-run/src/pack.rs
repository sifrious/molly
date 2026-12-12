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
    let mut candidates: Vec<(String, String)> = task
        .authorized_files
        .iter()
        .map(|path| {
            (
                path.clone(),
                "authorized file: the only file the patch may change".to_owned(),
            )
        })
        .collect();

    let listing = git(repo, &["ls-files"]).unwrap_or_default();

    for path in listing.lines() {
        if candidates.iter().any(|(known, _)| known == path) || !path.starts_with("tests/") {
            continue;
        }

        let content = std::fs::read_to_string(repo.join(path)).unwrap_or_default();

        if let Some(symbol) = task
            .symbols
            .iter()
            .find(|symbol| content.contains(symbol.as_str()))
        {
            candidates.push((
                path.to_owned(),
                format!("protected test that references `{symbol}`"),
            ));
        }
    }

    let mut pack = Vec::new();
    let mut dropped = Vec::new();
    let mut used = 0;

    for (path, reason) in candidates {
        let content = std::fs::read_to_string(repo.join(&path)).unwrap_or_default();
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
