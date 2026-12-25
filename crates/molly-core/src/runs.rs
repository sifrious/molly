//! What the dashboard shows about the runs on this machine, read from each run's journal,
//! its frozen task and workflow, and its evidence bundle. A file that is there and cannot
//! be read is named, and a run whose journal cannot be read is shown with a status that
//! says so, rather than hidden.
//!
//! Nothing is invented from agent messages, and nothing is written. The values still hold
//! local paths and whatever a command printed: the dashboard scrubs them before it shows
//! them.

use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};

use molly_run::{Workflow, events, journal, legacy, load_workflow, view};
use serde_json::{Value, json};

use crate::dashboard::Sources;

mod files;

/// The files that hold the record of a run; only an old run has the second one.
const RECORD: [&str; 2] = ["journal.jsonl", "checkpoints.jsonl"];

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 100
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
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

/// The directory of a run, or of its evidence, whose listing name is exactly `id`.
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

/// What the directory of a run holds. `task` is null when there is none, and `unreadable` names
/// the files that are there and could not be read.
struct Run {
    entries: Vec<Value>,
    timeline: Vec<Value>,
    workflow: Option<Workflow>,
    task: Value,
    /// The status of a run whose record could not be read. It has no entries and no timeline.
    unread: Option<&'static str>,
    unreadable: Vec<Value>,
}

impl Run {
    fn status(&self) -> &'static str {
        self.unread.unwrap_or_else(|| view::status(&self.entries))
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

/// The status of a run whose record could not be read for this reason.
fn unread_status(reason: ErrorKind) -> &'static str {
    match reason {
        ErrorKind::InvalidData => "journal_corrupt",
        ErrorKind::FileTooLarge => "journal_too_large",
        _ => "journal_unreadable",
    }
}

/// The record of a run when its files may be read, or the file that gave no record and why.
fn read_record(
    dir: &Path,
    id: &str,
    workflow: Option<&Workflow>,
    pack: Option<&Value>,
) -> Result<(Vec<Value>, Vec<Value>), (PathBuf, Error)> {
    for name in RECORD {
        let path = dir.join(name);
        if let Err(error) = files::check(&path, files::JOURNAL_LIMIT)
            && error.kind() != ErrorKind::NotFound
        {
            return Err((path, error));
        }
    }
    read_run(dir, id, workflow, pack).map_err(|error| (dir.join(RECORD[0]), error))
}

/// The run in this directory. `None` when there is no record or nothing in it. A record that
/// is there and cannot be read gives a run without entries, and is named in `unreadable`.
fn load(dir: &Path, id: &str, pack: Option<&Value>) -> Option<Run> {
    let mut unreadable = Vec::new();
    let parse = |bytes: &[u8]| load_workflow(bytes).ok();
    let workflow = files::take(&dir.join("workflow.yaml"), parse, &mut unreadable);
    let task = files::take(&dir.join("task.json"), files::object, &mut unreadable);
    let (entries, timeline, unread) = match read_record(dir, id, workflow.as_ref(), pack) {
        Ok((entries, _)) if entries.is_empty() => return None,
        Ok((entries, timeline)) => (entries, timeline, None),
        Err((path, error)) => {
            unreadable.push(files::note(&path, &error)?);
            (Vec::new(), Vec::new(), Some(unread_status(error.kind())))
        }
    };
    Some(Run {
        entries,
        timeline,
        workflow,
        task: task.unwrap_or_default(),
        unread,
        unreadable,
    })
}

/// Every run under the state root, newest first.
#[cfg(test)]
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
                "title": run.task["title"].as_str().unwrap_or_default(),
                "status": run.status(),
                "concluded": !result.is_null(),
                "verdict": result["verdict"],
                "attempts": result["attempts"],
                "created_at_ms": created_at_ms,
                "updated_at_ms": updated_at_ms,
                "unreadable": run.unreadable,
            }))
        })
        .collect();
    runs.sort_by_key(|run| std::cmp::Reverse(run["created_at_ms"].as_u64().unwrap_or(0)));
    runs
}

/// Every run under the state root with telemetry metrics for dashboard visualizations.
#[must_use]
pub fn list_runs_enriched(sources: &Sources) -> Vec<Value> {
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
            let created_at_ms = run.entries.first().and_then(|e| e["at_ms"].as_u64());
            let updated_at_ms = run.entries.last().and_then(|e| e["at_ms"].as_u64());
            let receipts = view::receipts(&run.entries);
            let last_diff = receipts
                .iter()
                .rev()
                .find(|(name, _)| name.starts_with("verify-"))
                .and_then(|(_, r)| r["diff"].as_str())
                .unwrap_or_default();
            let stats = diff_stats(last_diff);
            Some(json!({
                "run_id": id,
                "title": run.task["title"].as_str().unwrap_or_default(),
                "status": run.status(),
                "concluded": !result.is_null(),
                "verdict": result["verdict"],
                "attempts": result["attempts"],
                "failed_attempts": result["failed_attempts"],
                "model_requests": result["model_requests"],
                "prompt_tokens": result["prompt_tokens"],
                "completion_tokens": result["completion_tokens"],
                "wall_ms": result["wall_ms"],
                "diff_added": stats["added"],
                "diff_removed": stats["removed"],
                "diff_files": stats["files"],
                "created_at_ms": created_at_ms,
                "updated_at_ms": updated_at_ms,
                "unreadable": run.unreadable,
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
    let mut unreadable = Vec::new();
    let evidence = resolve_run_dir(&sources.evidence, id);
    let pack = evidence
        .as_ref()
        .and_then(|dir| files::take(&dir.join("pack.json"), files::object, &mut unreadable));
    let evidence_files = evidence
        .as_ref()
        .and_then(|dir| files::take(&dir.join("bundle.sha256"), files::manifest, &mut unreadable));
    let mut run = load(&dir, id, pack.as_ref())?;
    run.unreadable.extend(unreadable);
    let task = &run.task;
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

    let prompt_map = load_prompts(&dir);
    let models: Vec<Value> = receipts
        .iter()
        .filter(|(name, _)| name.starts_with("model-"))
        .map(|(_, receipt)| {
            let mut item = json!({
                "attempt": receipt["attempt"],
                "stage": receipt["stage"],
                "model": workflow_model,
                "epoch": receipt["epoch"],
                "prompt_tokens": receipt["prompt_tokens"],
                "completion_tokens": receipt["completion_tokens"],
                "request_ms": receipt["request_ms"],
                "error": receipt["error"],
                "response": receipt["response"].as_str().unwrap_or_default(),
            });
            let sidecar_prompt = receipt["attempt"]
                .as_u64()
                .zip(receipt["stage"].as_str())
                .and_then(|(a, s)| prompt_map.get(&(a, s.to_owned())))
                .map(String::as_str);
            let prompt_text = receipt
                .get("prompt")
                .and_then(Value::as_str)
                .filter(|p| !p.is_empty())
                .or(sidecar_prompt);
            if let Some(obj) = item.as_object_mut() {
                if let Some(prompt) = prompt_text {
                    obj.insert("prompt".to_owned(), Value::String(prompt.to_owned()));
                }
            }
            item
        })
        .collect();
    let warmup_ms = run
        .entries
        .iter()
        .rev()
        .find(|e| e["phase"].as_str() == Some("warmup"))
        .and_then(|e| e["request_ms"].as_u64());
    let custom_steps: Vec<Value> = molly_run::custom_steps::load_steps(&sources.state)
        .ok()
        .map(|all| {
            let repo = task["repo"].as_str().unwrap_or_default();
            let task_id = task["id"].as_str().unwrap_or_default();
            let auth_files: Vec<String> = task["authorized_files"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            molly_run::custom_steps::resolve_steps(&all, repo, task_id, &auth_files, None)
                .into_iter()
                .filter_map(|step| serde_json::to_value(step).ok())
                .collect()
        })
        .unwrap_or_default();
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

    let mut stages = json!({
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
    });
    if let Some(obj) = stages.as_object_mut() {
        if let Some(ms) = warmup_ms {
            obj.insert("warmup_ms".to_owned(), json!(ms));
        }
        if !custom_steps.is_empty() {
            obj.insert("custom_steps".to_owned(), Value::Array(custom_steps));
        }
    }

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
        "stages": stages,
        "timeline": timeline,
        "evidence": {"dir": format!("<evidence>/{id}"), "present": evidence.is_some(), "files": evidence_files.unwrap_or_default()},
        "unreadable": run.unreadable,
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
    cut(&mut view["stages"]["model"]["attempts"], "prompt", 8000);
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
    let (entries, _) = read_run(&dir, id, None, None).ok()?;
    let receipts = view::receipts(&entries);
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

fn load_prompts(dir: &Path) -> std::collections::HashMap<(u64, String), String> {
    let mut map = std::collections::HashMap::new();
    let path = dir.join("prompts.jsonl");
    let Ok(meta) = std::fs::metadata(&path) else {
        return map;
    };
    if meta.len() > 4 * 1024 * 1024 {
        return map;
    }
    let Ok(content) = std::fs::read_to_string(&path) else {
        return map;
    };
    for line in content.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let (Some(a), Some(s), Some(p)) = (
            v["attempt"].as_u64(),
            v["stage"].as_str(),
            v["prompt"].as_str(),
        ) {
            if !p.is_empty() {
                map.insert((a, s.to_owned()), p.to_owned());
            }
        }
    }
    map
}
