//! Port of `src/Actions/ExportTaskJournal.php`: build the payload of a task or a workspace from
//! the saved records, redact it, render it and write it under `.molly`.

use std::path::Path;

use molly_bloom::display_status::DisplayStatus;
use molly_settings::{CodedError, Expected, JournalRenderer, JournalWriter, at, clock, sha256_hex};
use serde_json::{Map, Value, json};

use super::digest::task_files_digest;
use super::lifecycle::{Event, Log, read_events};
use super::redaction::Redaction;
use super::store::{Run, Store, Task, is_uuid};
use super::time::Timestamp;
use super::{at_text, workspace_root};

/// What `handle` returns: where the task journal is, and how many attempts it lists.
pub struct TaskJournal {
    pub path: String,
    pub task_id: String,
    pub attempt_count: usize,
}

/// What `forWorkspace` returns.
pub struct ProjectJournal {
    pub journal_path: String,
    pub glossary_path: String,
}

/// Exports journals from one database.
pub struct Exporter<'a> {
    pub store: &'a Store,
    pub redaction: &'a Redaction,
}

const EVENT_QUERY: &str =
    "select event_id, type, task_id, run_id, occurred_at, payload from molly_lifecycle_events";

fn iso(stamp: Option<&Timestamp>) -> Value {
    stamp.map_or(Value::Null, |stamp| Value::String(stamp.iso8601()))
}

fn strings(value: Vec<String>) -> Value {
    Value::Array(value.into_iter().map(Value::String).collect())
}

fn nickname(task: &Task) -> String {
    task.nickname
        .clone()
        .unwrap_or_else(|| "Unnamed".to_owned())
}

fn test_digest(task: &Task) -> String {
    task.test_digest
        .clone()
        .unwrap_or_else(|| "none".to_owned())
}

/// `array_values($value ?? [])`.
fn array_values(value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.clone()),
        Value::Object(map) => Value::Array(map.values().cloned().collect()),
        _ => Value::Array(Vec::new()),
    }
}

/// One line of the project journal, in the order the entries are sorted.
struct Entry {
    created: Option<String>,
    is_run: bool,
    id: String,
    task: usize,
    run: Option<usize>,
}

impl Exporter<'_> {
    /// `handle($reference)`: write the journal of one task.
    pub fn handle(&self, reference: &str) -> Result<TaskJournal, CodedError> {
        let task = self.find_task(reference)?;
        if !is_uuid(&task.id) {
            return Err(CodedError::new(
                "JOURNAL_PATH_INVALID: A task journal requires a valid task UUID.",
            ));
        }

        let root = workspace_root(&task.workspace)?;
        let directory = format!("{root}/.molly/journal");
        let path = format!("{directory}/{}.md", task.id);
        let runs = self.store.runs_of(&task.id, self.redaction)?;
        // Redact before rendering: Markdown escaping changes a secret such as sk-... into
        // sk\-..., which the redactor no longer recognizes.
        let payload = self.task_payload(&task, &runs)?;
        let redacted = self.redaction.value(&payload, Some(&root))?;
        let markdown = JournalRenderer.render_task(&redacted)?;
        JournalWriter.prepare_molly_directory(&root)?;
        self.write(&root, &path, &markdown)?;

        Ok(TaskJournal {
            path,
            task_id: task.id,
            attempt_count: runs.len(),
        })
    }

    /// `Task::findOrRefuse($reference)`.
    pub fn find_task(&self, reference: &str) -> Result<Task, CodedError> {
        self.store
            .find_task(reference, self.redaction)?
            .ok_or_else(|| CodedError::new("TASK_NOT_FOUND: No saved task has that name or ID. List saved tasks with php artisan molly:tasks."))
    }

    /// `forWorkspace($workspace)`: write the project journal and the glossary.
    pub fn for_workspace(&self, workspace: &str) -> Result<ProjectJournal, CodedError> {
        let root = workspace_root(workspace)?;
        let tasks = self.store.tasks_in(&root, self.redaction)?;
        let mut runs = Vec::new();
        for task in &tasks {
            runs.push(self.store.runs_of(&task.id, self.redaction)?);
        }

        // One entry per task and per run, in creation order.
        let mut entries: Vec<Entry> = Vec::new();
        for (position, task) in tasks.iter().enumerate() {
            entries.push(Entry {
                created: task.created_at.as_ref().map(Timestamp::iso_utc_millis),
                is_run: false,
                id: task.id.clone(),
                task: position,
                run: None,
            });
            for (index, run) in runs.get(position).into_iter().flatten().enumerate() {
                entries.push(Entry {
                    created: run.created_at.as_ref().map(Timestamp::iso_utc_millis),
                    is_run: true,
                    id: run.id.clone(),
                    task: position,
                    run: Some(index),
                });
            }
        }
        entries.sort_by(|left, right| {
            (&left.created, left.is_run, left.id.as_bytes()).cmp(&(
                &right.created,
                right.is_run,
                right.id.as_bytes(),
            ))
        });

        let mut payloads = Vec::new();
        for entry in &entries {
            let Some(task) = tasks.get(entry.task) else {
                continue;
            };
            let run = entry
                .run
                .and_then(|index| runs.get(entry.task).and_then(|list| list.get(index)));
            payloads.push(match (run, entry.run) {
                (Some(run), Some(index)) => attempt_entry(task, run, index + 1),
                _ => self.task_entry(task)?,
            });
        }

        let journal_path = format!("{root}/.molly/JOURNAL.md");
        let glossary_path = format!("{root}/.molly/GLOSSARY.md");
        JournalWriter.prepare_molly_directory(&root)?;
        self.update_glossary(&root, &glossary_path)?;
        let redacted = self.redaction.value(&Value::Array(payloads), Some(&root))?;
        self.write(
            &root,
            &journal_path,
            &JournalRenderer.render_project(&redacted)?,
        )?;

        Ok(ProjectJournal {
            journal_path,
            glossary_path,
        })
    }

    /// `writeProject($workspace)`: report what happened instead of failing.
    pub fn write_project(&self, workspace: &str) -> Map<String, Value> {
        let mut result = Map::new();
        match self.for_workspace(workspace) {
            Ok(written) => {
                result.insert("status".to_owned(), json!("written"));
                result.insert("journal_path".to_owned(), json!(written.journal_path));
                result.insert("glossary_path".to_owned(), json!(written.glossary_path));
            }
            Err(error) => {
                result.insert("status".to_owned(), json!("unavailable"));
                result.insert("reason".to_owned(), json!(error.0));
            }
        }
        result.insert("checked_at".to_owned(), json!(clock::now_iso()));

        result
    }

    fn task_entry(&self, task: &Task) -> Result<Value, CodedError> {
        let log = self.recorded_log(task)?;
        Ok(json!({
            "kind": "task",
            "id": task.id,
            "nickname": nickname(task),
            "status": task.status,
            "created_at": iso(task.created_at.as_ref()),
            "updated_at": iso(task.updated_at.as_ref()),
            "test_path": task.test_path,
            "allow_test_edits": task.allow_test_edits,
            "test_digest": test_digest(task),
            "test_lock_lines": strings(self.test_lock_lines(task)?),
            "issue_lines": strings(self.issue_lines(task, &log)?),
            "lifecycle_lines": strings(self.lifecycle_summary(task, &log)?),
            "prompt": task.prompt,
        }))
    }

    fn task_payload(&self, task: &Task, runs: &[Run]) -> Result<Value, CodedError> {
        let log = self.recorded_log(task)?;
        Ok(json!({
            "id": task.id,
            "nickname": nickname(task),
            "status": task.status,
            "created_at": iso(task.created_at.as_ref()),
            "updated_at": iso(task.updated_at.as_ref()),
            "stop_requested_at": task.stop_requested_at.as_ref().map_or_else(|| json!("No"), |stamp| json!(stamp.iso8601())),
            "test_path": task.test_path,
            "allow_test_edits": task.allow_test_edits,
            "test_digest": test_digest(task),
            "test_lock_lines": strings(self.test_lock_lines(task)?),
            "issue_lines": strings(self.issue_lines(task, &log)?),
            "lifecycle_lines": strings(self.lifecycle_summary(task, &log)?),
            "prompt": task.prompt,
            "paths": array_values(&task.paths),
            "runs": runs.iter().map(run_payload).collect::<Vec<_>>(),
        }))
    }

    /// `escapeRedacted`: a string is redacted with the secrets of the workspace, then escaped.
    fn escape_text(&self, text: &str, workspace: &str) -> Result<String, CodedError> {
        let redacted = self.redaction.text(text.as_bytes(), Some(workspace))?;

        Ok(molly_settings::text::escape_bytes(&redacted))
    }

    /// `testLockLines($task)`.
    fn test_lock_lines(&self, task: &Task) -> Result<Vec<String>, CodedError> {
        let Some(lock) = at(&task.source, "test_lock").filter(|lock| lock.is_object()) else {
            return Ok(Vec::new());
        };
        if at(lock, "approved_by").is_none() {
            return Ok(Vec::new());
        }
        let Some(after) = task.test_digest.as_deref() else {
            return Ok(Vec::new());
        };

        let mut lines = vec![format!(
            "- Locked test digest: {}",
            self.escape_text(after, &task.workspace)?
        )];
        for (key, label) in [
            ("before_digest", "Previous test digest"),
            ("approved_by", "Test lock approved by"),
            ("reason", "Test lock reason"),
        ] {
            if let Some(text) = at_text(lock, key) {
                lines.push(format!(
                    "- {label}: {}",
                    self.escape_text(text, &task.workspace)?
                ));
            }
        }

        Ok(lines)
    }

    /// `issueLines($task)`.
    fn issue_lines(&self, task: &Task, log: &Log) -> Result<Vec<String>, CodedError> {
        let source = &task.source;
        let Some(url) = at_text(source, "issue_url") else {
            return Ok(Vec::new());
        };

        let mut lines = vec![format!(
            "- GitHub issue: {}",
            self.escape_text(url, &task.workspace)?
        )];
        for (key, label) in [
            ("issue_digest", "Issue digest"),
            ("github_comment_url", "GitHub comment"),
        ] {
            if let Some(text) = at_text(source, key) {
                lines.push(format!(
                    "- {label}: {}",
                    self.escape_text(text, &task.workspace)?
                ));
            }
        }
        if let Some((url, sha)) = recorded_pull_request(task, log) {
            lines.push(format!(
                "- Recorded pull request: {}",
                self.escape_text(url, &task.workspace)?
            ));
            if let Some(sha) = sha {
                lines.push(format!(
                    "- Recorded merge SHA: {}",
                    self.escape_text(&sha, &task.workspace)?
                ));
            }
        }

        Ok(lines)
    }

    /// `lifecycleSummary($task)`: the display status and every recorded lifecycle event.
    fn lifecycle_summary(&self, task: &Task, log: &Log) -> Result<Vec<String>, CodedError> {
        let status = self.display_status(task, log);
        let mut lines = vec![format!(
            "- Display status: {}",
            self.escape_text(status.as_str(), &task.workspace)?
        )];
        for event in self.history(&task.workspace)?.events_of(&task.id) {
            lines.push(format!(
                "- Lifecycle: {}",
                self.escape_text(&lifecycle_line(event), &task.workspace)?
            ));
        }

        Ok(lines)
    }

    /// `RecordLifecycleEvent::load($workspace)`: the file merged with the recorded rows.
    fn history(&self, workspace: &str) -> Result<Log, CodedError> {
        let root = workspace_root(workspace)?;
        let file = format!("{}/.molly/lifecycle.jsonl", root.trim_end_matches('/'));
        let text = if Path::new(&file).is_file() {
            let bytes = std::fs::read(&file).map_err(|error| {
                CodedError::new(format!(
                    "file_get_contents({file}): Failed to open stream: {}",
                    molly_settings::directory::reason(&error)
                ))
            })?;

            String::from_utf8_lossy(&bytes).into_owned()
        } else {
            String::new()
        };
        let recorded = read_events(
            self.store.connection(),
            &format!("{EVENT_QUERY} where workspace = ?1 order by sequence"),
            &root,
        )?;

        Ok(Log::history(&text, recorded))
    }

    /// Canonical status and PR evidence use ordered database rows, never the local history file.
    fn recorded_log(&self, task: &Task) -> Result<Log, CodedError> {
        let mut log = Log::default();
        for event in read_events(
            self.store.connection(),
            &format!("{EVENT_QUERY} where task_id = ?1 order by sequence"),
            &task.id,
        )? {
            log.record(event);
        }

        Ok(log)
    }

    fn display_status(&self, task: &Task, log: &Log) -> DisplayStatus {
        let mut status = log.display_status(&task.id, None);
        if status == Some(DisplayStatus::AwaitingApproval) && log.has_approval_resolved(&task.id) {
            // The files are read only when an approval depends on them.
            let paths: Option<Vec<String>> = match &task.paths {
                Value::Array(items) => items
                    .iter()
                    .map(|item| item.as_str().map(str::to_owned))
                    .collect(),
                _ => Some(Vec::new()),
            };
            let digest =
                paths.and_then(|paths| task_files_digest(&task.workspace, &task.test_path, &paths));
            status = log.display_status(&task.id, digest.as_deref());
        }

        status.unwrap_or_else(|| without_events(task))
    }

    /// `updateGlossary($root, $path)`.
    fn update_glossary(&self, root: &str, path: &str) -> Result<(), CodedError> {
        let writer = JournalWriter;
        writer.validate_file(path)?;
        let existing = if Path::new(path).is_file() {
            Some(std::fs::read(path).map_err(|_| {
                CodedError::new(
                    "JOURNAL_WRITE_FAILED: Molly could not read an existing journal support file.",
                )
            })?)
        } else {
            None
        };

        let renderer = JournalRenderer;
        let current = existing.clone().unwrap_or_default();
        let link = renderer.glossary_source_link(root);
        let contents = renderer.replace_managed_glossary(&current, Some(&link))?;
        if contents != current {
            let expected = existing
                .as_deref()
                .map_or(Expected::Absent, |bytes| Expected::Hash(sha256_hex(bytes)));
            writer.replace_file(path, &contents, &expected)?;
        }

        Ok(())
    }

    /// `write($root, $path, $markdown)`: redact the text once more, then replace the file.
    fn write(&self, root: &str, path: &str, markdown: &str) -> Result<(), CodedError> {
        JournalWriter.ensure_directory(&format!("{root}/.molly"))?;
        let contents = self.redaction.text(markdown.as_bytes(), Some(root))?;

        JournalWriter.replace_file(path, &contents, &Expected::Skip)
    }
}

fn attempt_entry(task: &Task, run: &Run, number: usize) -> Value {
    json!({
        "kind": "attempt",
        "number": number,
        "task_id": task.id,
        "nickname": nickname(task),
        "run": run_payload(run),
    })
}

fn run_payload(run: &Run) -> Value {
    let report = match &run.report {
        Value::Array(_) | Value::Object(_) => run.report.clone(),
        _ => Value::Array(Vec::new()),
    };

    json!({
        "id": run.id,
        "status": run.status,
        "created_at": iso(run.created_at.as_ref()),
        "updated_at": iso(run.updated_at.as_ref()),
        "report": report,
    })
}

/// `lifecycleLine($event)`: the type, then the URL and the SHA when the payload has them.
fn lifecycle_line(event: &Event) -> String {
    let mut line = event.kind.clone();
    if let Some(url) = at_text(&event.payload, "url").filter(|url| !url.is_empty()) {
        line.push(' ');
        line.push_str(url);
    }
    let sha = at(&event.payload, "sha").or_else(|| at(&event.payload, "merge_sha"));
    if let Some(sha) = sha.and_then(Value::as_str).filter(|sha| !sha.is_empty()) {
        line.push(' ');
        line.push_str(sha);
    }

    line
}

/// Mirrors PHP InspectTask's typed, ordered PR evidence and validated legacy fallback.
fn recorded_pull_request<'a>(task: &'a Task, log: &'a Log) -> Option<(&'a str, Option<String>)> {
    let repository = at_text(&task.source, "repository");
    let mut linked = None;
    for event in log.events_of(&task.id) {
        let Some(url) = at_text(&event.payload, "url") else {
            continue;
        };
        let Some((repo, kind, number)) = github_issue_or_pull(url) else {
            continue;
        };
        match event.known_type() {
            Some("pull_request_opened")
                if kind == "pull"
                    && repository.is_none_or(|expected| expected == repo)
                    && number.parse::<i64>().is_ok()
                    && linked.as_ref().is_none_or(|(current, _)| *current != url) =>
            {
                linked = Some((url, None));
            }
            Some("merged") => {
                if let Some((_, sha)) = linked.as_mut().filter(|(current, _)| *current == url) {
                    *sha = merge_sha(at_text(&event.payload, "sha"));
                }
            }
            _ => {}
        }
    }

    linked.or_else(|| {
        let legacy = at(&task.source, "linked_pr")?;
        let url = at_text(legacy, "url")?;
        github_issue_or_pull(url)?;
        Some((url, merge_sha(at_text(legacy, "merge_sha"))))
    })
}

fn merge_sha(sha: Option<&str>) -> Option<String> {
    sha.filter(|sha| sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
}

/// Matches the exact GitHub URL grammar used by InspectTask::httpsUrl.
fn github_issue_or_pull(url: &str) -> Option<(&str, &str, &str)> {
    let path = url.strip_prefix("https://github.com/")?;
    let (repo, endpoint) = path.rsplit_once('/')?;
    let (repo, kind) = repo.rsplit_once('/')?;
    let (owner, name) = repo.split_once('/')?;
    let valid_name = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-');
    (matches!(kind, "issues" | "pull")
        && owner
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !name.is_empty()
        && name.bytes().all(valid_name)
        && endpoint
            .as_bytes()
            .first()
            .is_some_and(|b| matches!(b, b'1'..=b'9'))
        && endpoint.bytes().all(|b| b.is_ascii_digit()))
    .then_some((repo, kind, endpoint))
}

/// `DisplayStatus::withoutEvents($task->status, $task->source['linked_pr'] ?? null)`.
fn without_events(task: &Task) -> DisplayStatus {
    let linked = at(&task.source, "linked_pr");
    if linked
        .and_then(|linked| at_text(linked, "merge_sha"))
        .is_some()
    {
        return DisplayStatus::Merged;
    }
    if linked.and_then(|linked| at_text(linked, "url")).is_some() {
        return DisplayStatus::Approved;
    }

    match task.status.as_str() {
        "running" => DisplayStatus::Running,
        "completed" => DisplayStatus::AwaitingApproval,
        "failed" => DisplayStatus::Failed,
        "stopped" => DisplayStatus::Stopped,
        _ => DisplayStatus::Pending,
    }
}
