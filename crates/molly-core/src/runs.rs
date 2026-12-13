//! What the dashboard shows about the runs on this machine, read from each run's journal,
//! its frozen task and workflow, and its evidence bundle. A run with a damaged journal
//! is shown as `journal_corrupt` rather than hidden.
//!
//! Nothing is invented from agent messages, and nothing is written. The values still hold
//! local paths and whatever a command printed: the dashboard scrubs them before it shows
//! them.

use std::path::{Path, PathBuf};

use molly_run::{Workflow, events, journal, legacy, load_workflow, view};
use serde_json::{Value, json};

use crate::dashboard::Sources;

mod files;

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

/// One run's journal entries, event timeline, workflow and damage flag.
/// `damaged` means the journal could not be trusted, so `entries` and
/// `timeline` are empty.
struct Run {
    entries: Vec<Value>,
    timeline: Vec<Value>,
    workflow: Option<Workflow>,
    damaged: bool,
}

impl Run {
    fn status(&self) -> &'static str {
        if self.damaged {
            "journal_corrupt"
        } else {
            view::status(&self.entries)
        }
    }
}

/// Read a run's journal entries and event timeline, falling back to the legacy record.
fn read_run(
    dir: &Path,
    id: &str,
    workflow: Option<&Workflow>,
    pack: Option<&Value>,
) -> std::io::Result<(Vec<Value>, Vec<Value>)> {
    if let Some(old_run) = legacy::read(dir, id)? {
        return Ok((old_run.entries, old_run.timeline));
    }
    let entries = journal::read(dir, id)?;
    let timeline = events::timeline(id, &entries, workflow, pack);
    Ok((entries, timeline))
}

/// Load a run from its journal, falling back to the legacy record for old runs.
///
/// Returns `None` when the run cannot be read or has nothing in it, and a
/// damaged run (with no entries) so the dashboard can show the corruption.
fn load(dir: &Path, id: &str, pack: Option<&Value>) -> Option<Run> {
    let workflow = std::fs::read(dir.join("workflow.yaml"))
        .ok()
        .and_then(|bytes| load_workflow(&bytes).ok());
    match read_run(dir, id, workflow.as_ref(), pack) {
        Ok((entries, _)) if entries.is_empty() => None,
        Ok((entries, timeline)) => Some(Run {
            entries,
            timeline,
            workflow,
            damaged: false,
        }),
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => Some(Run {
            entries: Vec::new(),
            timeline: Vec::new(),
            workflow,
            damaged: true,
        }),
        Err(_) => None,
    }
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
            let run = load(&dir, &id, None)?;
            let result = view::conclusion(&run.entries).unwrap_or(Value::Null);
            let created_at_ms = run
                .entries
                .first()
                .and_then(|entry| entry["at_ms"].as_u64());
            let updated_at_ms = run.entries.last().and_then(|entry| entry["at_ms"].as_u64());
            Some(json!({
                "run_id": id,
                "title": task_title(&dir),
                "status": run.status(),
                "concluded": !result.is_null(),
                "verdict": result["verdict"],
                "attempts": result["attempts"],
                "created_at_ms": created_at_ms,
                "updated_at_ms": updated_at_ms,
            }))
        })
        .collect();
    runs.sort_by_key(|run| std::cmp::Reverse(run["created_at_ms"].as_u64().unwrap_or(0)));
    runs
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
    let evidence_dir = sources.evidence.join(id);
    let pack = read_json(&evidence_dir.join("pack.json"));
    let run = load(&dir, id, pack.as_ref())?;
    let task = read_json(&dir.join("task.json")).unwrap_or(Value::Null);
    let result = view::conclusion(&run.entries).unwrap_or(Value::Null);
    let event = |name: &str| {
        run.timeline
            .iter()
            .rev()
            .find(|line| line["event"] == name)
            .map(|line| line["data"].clone())
    };
    let receipts = view::receipts(&run.entries);
    let workflow_model = run
        .workflow
        .as_ref()
        .and_then(|workflow| workflow.stage("agent.patch"))
        .and_then(|stage| stage.model.clone());

    let models: Vec<Value> = receipts
        .iter()
        .filter(|(name, _)| name.starts_with("model-"))
        .map(|(_, receipt)| {
            json!({
                "attempt": receipt["attempt"],
                "stage": receipt["stage"],
                "model": workflow_model,
                "epoch": receipt["epoch"],
                "prompt_tokens": receipt["prompt_tokens"],
                "completion_tokens": receipt["completion_tokens"],
                "request_ms": receipt["request_ms"],
                "error": receipt["error"],
                "response": receipt["response"].as_str().unwrap_or_default(),
            })
        })
        .collect();
    let interrupted: Vec<Value> = receipts
        .iter()
        .filter(|(name, _)| name.starts_with("interrupted-"))
        .map(|(_, receipt)| {
            json!({"attempt": receipt["attempt"], "epoch": receipt["epoch"], "note": receipt["note"]})
        })
        .collect();
    let verifications: Vec<Value> = receipts
        .iter()
        .filter(|(name, _)| name.starts_with("verify-"))
        .map(|(_, receipt)| {
            let diff = receipt["diff"].as_str().unwrap_or_default();
            let verdict = &receipt["verdict"];
            json!({
                "attempt": receipt["attempt"],
                "diff_sha256": receipt["diff_sha256"],
                "diff_stats": diff_stats(diff),
                "diff": diff,
                "outcome": verdict["outcome"],
                "blockers": verdict["blockers"],
                "uncertainty": verdict["uncertainty"],
                "checks": verdict["checks"].as_array().map(|checks| checks.iter().map(|check| json!({"check": check["check"], "result": check["result"]})).collect::<Vec<_>>()),
                "protected_tests_confirmed": verdict["checks"].as_array().and_then(|checks| checks.iter().find(|check| check["check"] == "commands")).map(|check| check["detail"]["protected_tests_confirmed"].clone()),
                "commands": verdict["commands"].as_array().map(|commands| commands.iter().map(|command| json!({"cmd": command["cmd"], "exit_code": command["exit_code"], "timed_out": command["timed_out"], "duration_ms": command["duration_ms"]})).collect::<Vec<_>>()),
            })
        })
        .collect();

    let first_ms = run
        .timeline
        .first()
        .and_then(|line| line["at_ms"].as_u64())
        .unwrap_or(0);
    let timeline: Vec<Value> = run
        .timeline
        .iter()
        .map(|line| {
            json!({
                "seq": line["seq"],
                "epoch": line["epoch"],
                "t_ms": line["at_ms"].as_u64().map(|at| at.saturating_sub(first_ms)),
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

    let view = json!({
        "run_id": id,
        "status": run.status(),
        "concluded": !result.is_null(),
        "result": {
            "verdict": result["verdict"],
            "attempts": result["attempts"],
            "failed_attempts": result["failed_attempts"],
            "model_requests": result["model_requests"],
            "prompt_tokens": result["prompt_tokens"],
            "completion_tokens": result["completion_tokens"],
            "wall_ms": result["wall_ms"],
            "epoch": result["epoch"],
            "resumed": result["resumed"],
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
                "workflow": run.workflow.as_ref().map(|workflow| workflow.name.as_str()),
                "base": view::base(&run.entries).map(|(revision, _)| revision),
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

/// The view with the replies of the model and the diffs cut to what a page can show.
/// It has to be clean already, because half of a secret that lies across the cut
/// looks like nothing that anybody would replace.
#[must_use]
pub fn shortened(mut view: Value) -> Value {
    let cut = |list: &mut Value, field: &str, limit: usize| {
        for attempt in list.as_array_mut().into_iter().flatten() {
            if let Some(text) = attempt.get(field).and_then(|value| value.as_str()) {
                attempt[field] = Value::String(excerpt(text, limit));
            }
        }
    };
    cut(&mut view["stages"]["model"]["attempts"], "response", 2000);
    cut(&mut view["stages"]["patch_and_verdict"], "diff", 8000);
    view
}

/// The line that warns a person about a `candidate.diff` that is not the patch that was checked,
/// with the place of the exact one. `None` when the file is that patch, or is not there.
#[must_use]
pub fn changed_patch(sources: &Sources, id: &str) -> Option<String> {
    let dir = resolve_run_dir(&sources.state, id)?;
    let dir = std::path::absolute(&dir).unwrap_or(dir);
    let run = load(&dir, id, None)?;
    let receipts = view::receipts(&run.entries);
    let (name, receipt) = receipts
        .into_iter()
        .rfind(|(name, _)| name.starts_with("verify-"))?;
    let exact = receipt["diff"].as_str()?;
    let candidate_path = sources.evidence.join(id).join("candidate.diff");
    let candidate = std::fs::read(&candidate_path).ok()?;
    if candidate == exact.as_bytes() {
        return None;
    }
    let epoch = receipt["epoch"].as_u64()?;
    let verified_path = dir
        .join(view::verify_dir(&name, epoch))
        .join("candidate.diff");
    let place = match std::fs::read(&verified_path) {
        Ok(bytes) if bytes == exact.as_bytes() => verified_path.to_string_lossy().into_owned(),
        _ => format!(
            "result.diff of the last \"verify\" result in {}",
            dir.join("journal.jsonl").display()
        ),
    };
    Some(format!(
        "evidence.warn: candidate.diff is not the exact patch that was checked: a secret in it was replaced, or the file was changed. Do not apply it. The exact patch is {place}"
    ))
}

#[cfg(test)]
mod tests;
