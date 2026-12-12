//! What the dashboard shows about the runs on this machine, read from what each run
//! persisted.
//!
//! Nothing is invented from agent messages, and nothing is written. The values still hold
//! local paths and whatever a command printed: the dashboard scrubs them before it shows
//! them.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::dashboard::Sources;

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 100
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn task_title(dir: &Path) -> String {
    read_json(&dir.join("task.json"))
        .and_then(|task| task["title"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// A real directory, not a symlink. `is_dir` follows links; this does not.
fn real_run_dir(path: PathBuf) -> Option<PathBuf> {
    let metadata = std::fs::symlink_metadata(&path).ok()?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        None
    } else {
        Some(path)
    }
}

/// The run directory whose listing name is exactly `id`.
///
/// The comparison uses the directory entry's name, not `join`, so a request
/// for `upper` cannot open a directory named `UPPER` on a case-insensitive
/// filesystem. Symlinked run directories are refused.
fn resolve_run_dir(root: &Path, id: &str) -> Option<PathBuf> {
    if !valid_id(id) {
        return None;
    }
    for entry in std::fs::read_dir(root).ok()?.flatten() {
        if entry.file_name() != id {
            continue;
        }
        return real_run_dir(entry.path());
    }
    None
}

/// Every run under the state root, newest first.
#[must_use]
pub fn list_runs(sources: &Sources) -> Vec<Value> {
    let mut runs: Vec<Value> = std::fs::read_dir(&sources.state)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let id = entry.file_name().to_string_lossy().into_owned();
            if !valid_id(&id) {
                return None;
            }
            let dir = real_run_dir(entry.path())?;
            let state = read_json(&dir.join("run.json"))?;
            Some(json!({
                "run_id": id,
                "title": task_title(&dir),
                "status": state["status"],
                "concluded": state["concluded"] == true,
                "verdict": state["result"]["verdict"],
                "attempts": state["result"]["attempts"],
                "created_at_ms": state["created_at_ms"],
                "updated_at_ms": state["updated_at_ms"],
            }))
        })
        .collect();
    runs.sort_by_key(|run| std::cmp::Reverse(run["created_at_ms"].as_u64().unwrap_or(0)));
    runs
}

fn receipts(dir: &Path, prefix: &str) -> Vec<Value> {
    let mut found: Vec<(String, Value)> = std::fs::read_dir(dir.join("receipts"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let stem = name.strip_suffix(".json")?.to_owned();
            if !stem.starts_with(prefix) || name.starts_with('.') {
                return None;
            }
            read_json(&entry.path()).map(|value| (stem, value))
        })
        .collect();
    found.sort_by(|left, right| left.0.cmp(&right.0));
    found.into_iter().map(|(_, value)| value).collect()
}

fn excerpt(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n… ({} more bytes)", &text[..end], text.len() - end)
}

/// Files and line counts a unified diff changes.
fn diff_stats(diff: &str) -> Value {
    let mut files = Vec::new();
    let (mut added, mut removed) = (0, 0);
    for line in diff.lines() {
        if let Some(path) = line.strip_prefix("+++ b/") {
            files.push(path.to_owned());
            continue;
        }
        if line.starts_with("+++") || line.starts_with("---") {
            continue;
        }
        if line.starts_with('+') {
            added += 1;
        } else if line.starts_with('-') {
            removed += 1;
        }
    }
    json!({"files": files, "added": added, "removed": removed})
}

/// One run's stages, timeline and evidence. `None` when the run does not exist.
#[must_use]
pub fn run_view(sources: &Sources, id: &str) -> Option<Value> {
    let dir = resolve_run_dir(&sources.state, id)?;
    let state = read_json(&dir.join("run.json"))?;
    let task = read_json(&dir.join("task.json")).unwrap_or(Value::Null);
    let checkpoints: Vec<Value> = std::fs::read_to_string(dir.join("checkpoints.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let event = |name: &str| {
        checkpoints
            .iter()
            .rev()
            .find(|line| line["event"] == name)
            .map(|line| line["data"].clone())
    };
    let evidence_dir = sources.evidence.join(id);
    let pack = read_json(&evidence_dir.join("pack.json"));

    let models: Vec<Value> = receipts(&dir, "model-")
        .iter()
        .map(|receipt| {
            json!({
                "attempt": receipt["attempt"],
                "stage": receipt["stage"],
                "model": receipt["model"],
                "epoch": receipt["epoch"],
                "prompt_tokens": receipt["prompt_tokens"],
                "completion_tokens": receipt["completion_tokens"],
                "request_ms": receipt["request_ms"],
                "error": receipt["error"],
                "response": excerpt(receipt["response"].as_str().unwrap_or_default(), 2000),
            })
        })
        .collect();
    let interrupted: Vec<Value> = receipts(&dir, "interrupted-")
        .iter()
        .map(|receipt| json!({"attempt": receipt["attempt"], "epoch": receipt["epoch"], "note": receipt["note"]}))
        .collect();
    let verifications: Vec<Value> = receipts(&dir, "verify-")
        .iter()
        .map(|receipt| {
            let diff = receipt["diff"].as_str().unwrap_or_default();
            let verdict = &receipt["verdict"];
            json!({
                "attempt": receipt["attempt"],
                "diff_sha256": receipt["diff_sha256"],
                "diff_stats": diff_stats(diff),
                "diff": excerpt(diff, 8000),
                "outcome": verdict["outcome"],
                "blockers": verdict["blockers"],
                "uncertainty": verdict["uncertainty"],
                "checks": verdict["checks"].as_array().map(|checks| checks.iter().map(|check| json!({"check": check["check"], "result": check["result"]})).collect::<Vec<_>>()),
                "protected_tests_confirmed": verdict["checks"].as_array().and_then(|checks| checks.iter().find(|check| check["check"] == "commands")).map(|check| check["detail"]["protected_tests_confirmed"].clone()),
                "commands": verdict["commands"].as_array().map(|commands| commands.iter().map(|command| json!({"cmd": command["cmd"], "exit_code": command["exit_code"], "timed_out": command["timed_out"], "duration_ms": command["duration_ms"]})).collect::<Vec<_>>()),
            })
        })
        .collect();

    let first_ms = checkpoints
        .first()
        .and_then(|line| line["at_ms"].as_u64())
        .unwrap_or(0);
    let timeline: Vec<Value> = checkpoints
        .iter()
        .map(|line| {
            json!({
                "seq": line["seq"],
                "epoch": line["epoch"],
                "t_ms": line["at_ms"].as_u64().map_or(line["ms"].clone(), |at| json!(at.saturating_sub(first_ms))),
                "event": line["event"],
            })
        })
        .collect();

    let evidence_files: Vec<Value> = std::fs::read_to_string(evidence_dir.join("bundle.sha256"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.split_once("  "))
        .map(|(sha, file)| json!({"file": file, "sha256": sha}))
        .collect();

    let started = event("run.started").unwrap_or(Value::Null);
    let view = json!({
        "run_id": id,
        "status": state["status"],
        "concluded": state["concluded"] == true,
        "result": {
            "verdict": state["result"]["verdict"],
            "attempts": state["result"]["attempts"],
            "failed_attempts": state["result"]["failed_attempts"],
            "model_requests": state["result"]["model_requests"],
            "prompt_tokens": state["result"]["prompt_tokens"],
            "completion_tokens": state["result"]["completion_tokens"],
            "wall_ms": state["result"]["wall_ms"],
            "epoch": state["result"]["epoch"],
            "resumed": state["result"]["resumed"],
        },
        "stages": {
            "task": {
                "id": task["id"],
                "title": task["title"],
                "description": task["description"],
                "acceptance": task["acceptance"],
                "authorized_files": task["authorized_files"],
                "protected": task["protected"],
                "verification": task["verification"],
                "workflow": started["workflow"],
                "base": state["base"],
            },
            "retrieval": {
                "packed": event("context.packed"),
                "items": pack.as_ref().map(|pack| pack["items"].as_array().map(|items| items.iter().map(|item| json!({"path": item["path"], "reason": item["reason"], "bytes": item["bytes"]})).collect::<Vec<_>>())),
                "strategy": pack.as_ref().map(|pack| pack["strategy"].clone()),
            },
            "model": {"attempts": models, "interrupted": interrupted},
            "patch_and_verdict": verifications,
        },
        "timeline": timeline,
        "evidence": {"dir": format!("<evidence>/{id}"), "present": evidence_dir.is_dir(), "files": evidence_files},
    });

    Some(view)
}

#[cfg(test)]
mod tests;
