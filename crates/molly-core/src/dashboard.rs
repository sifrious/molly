//! A local, read-only view of persisted Molly runs (MME-9527, first slice).
//!
//! `molly-core serve` lists the runs under a state root and shows one run's stages: the
//! task, retrieval, model attempts, the patch and the independent verdict, with the
//! checkpoint timeline and the evidence files. Everything comes from what the run
//! persisted (`run.json`, `checkpoints.jsonl`, `receipts/`, `task.json`) and its evidence
//! bundle. Nothing is invented from agent messages, and nothing is written.
//!
//! It binds a loopback address only, answers GET and HEAD only, refuses a Host header
//! that is not loopback, never reads `lease.json`, and scrubs local paths and secrets
//! from everything it shows. This is not MME-9527's revision-bound recovery proof.

use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use molly_redaction::{EnvPair, Redactor, WorkspaceEnv};
use serde_json::{Value, json};

/// Where the dashboard reads from.
#[derive(Debug, Clone)]
pub struct Sources {
    pub state: PathBuf,
    pub evidence: PathBuf,
}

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

/// Replaces local paths and secret values in anything the dashboard shows.
pub struct Scrubber {
    prefixes: Vec<(String, &'static str)>,
    redactor: Redactor,
}

impl Scrubber {
    #[must_use]
    pub fn new(sources: &Sources) -> Self {
        let mut prefixes: Vec<(String, &'static str)> = Vec::new();
        let mut add = |path: &Path, label: &'static str| {
            let mut variants = vec![path.to_path_buf()];
            if let Ok(real) = std::fs::canonicalize(path) {
                variants.push(real);
            }
            if path.is_relative()
                && let Ok(cwd) = std::env::current_dir()
            {
                variants.push(cwd.join(path));
            }
            for variant in variants {
                let text = variant.to_string_lossy().trim_end_matches('/').to_owned();
                if text.len() > 1 && text.starts_with('/') {
                    prefixes.push((text, label));
                }
            }
        };
        add(&sources.state, "<state>");
        add(&sources.evidence, "<evidence>");
        if let Ok(cwd) = std::env::current_dir() {
            add(&cwd, "<repo>");
        }
        add(&std::env::temp_dir(), "<tmp>");
        if let Some(home) = std::env::var_os("HOME") {
            add(Path::new(&home), "<home>");
        }
        prefixes.sort_by_key(|pair| std::cmp::Reverse(pair.0.len()));
        prefixes.dedup();

        let environment: Vec<EnvPair> = std::env::vars_os()
            .map(|(name, value)| {
                (
                    name.to_string_lossy().into_owned(),
                    value.to_string_lossy().into_owned().into_bytes(),
                )
            })
            .collect();

        Self {
            prefixes,
            redactor: Redactor::new(&environment, &WorkspaceEnv::Absent),
        }
    }

    /// Scrub one string.
    #[must_use]
    pub fn text(&self, text: &str) -> String {
        let mut text = String::from_utf8_lossy(&self.redactor.text(text.as_bytes())).into_owned();
        for (prefix, label) in &self.prefixes {
            text = text.replace(prefix.as_str(), label);
        }
        for marker in [
            "/private/var/folders/",
            "/var/folders/",
            "/Users/",
            "/home/",
        ] {
            while let Some(start) = text.find(marker) {
                let end = text[start..]
                    .find(|c: char| {
                        c.is_whitespace() || matches!(c, '"' | '\'' | ')' | '(' | ',' | '<' | '>')
                    })
                    .map_or(text.len(), |offset| start + offset);
                text.replace_range(start..end, "<local path>");
            }
        }
        text
    }

    /// Scrub every string in a JSON value.
    #[must_use]
    pub fn value(&self, value: &Value) -> Value {
        match value {
            Value::String(text) => Value::String(self.text(text)),
            Value::Array(items) => {
                Value::Array(items.iter().map(|item| self.value(item)).collect())
            }
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(key, item)| (key.clone(), self.value(item)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }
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

/// One run's stages, timeline and evidence, scrubbed. `None` when the run does not exist.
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

    Some(Scrubber::new(sources).value(&view))
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

fn plain(value: &Value) -> String {
    match value {
        Value::Null => "—".to_owned(),
        Value::String(text) => text.clone(),
        Value::Array(items) => items.iter().map(plain).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

/// Like `plain`, but an empty list reads "none" rather than nothing.
fn listed(value: &Value) -> String {
    match value.as_array() {
        Some(items) if items.is_empty() => "none".to_owned(),
        _ => plain(value),
    }
}

fn badge(outcome: &str) -> String {
    let class = match outcome {
        "PASS" => "pass",
        "FAIL" => "fail",
        "" | "—" => "none",
        _ => "warn",
    };
    format!("<span class=\"badge {class}\">{}</span>", escape(outcome))
}

const STYLE: &str = "body{font:15px/1.5 -apple-system,system-ui,sans-serif;margin:0;background:#f6f7f9;color:#1d2330}header{background:#1d2330;color:#fff;padding:14px 28px}header a{color:#fff;text-decoration:none;font-weight:600}main{max-width:980px;margin:0 auto;padding:24px 28px}h1{font-size:22px;margin:0 0 4px}h2{font-size:16px;margin:0 0 10px}.muted{color:#667085}.card{background:#fff;border:1px solid #e4e7ec;border-radius:10px;padding:16px 18px;margin:14px 0}.step{display:inline-block;width:22px;height:22px;border-radius:11px;background:#1d2330;color:#fff;text-align:center;font-size:12px;line-height:22px;margin-right:8px}table{border-collapse:collapse;width:100%}td,th{text-align:left;padding:6px 8px;border-bottom:1px solid #eef0f3;vertical-align:top}pre{background:#0f1420;color:#dfe6f2;padding:12px;border-radius:8px;overflow:auto;font-size:12.5px;max-height:420px}.badge{padding:2px 9px;border-radius:9px;font-size:12px;font-weight:700}.pass{background:#d1fadf;color:#05603a}.fail{background:#fee4e2;color:#912018}.warn{background:#fef0c7;color:#93370d}.none{background:#eaecf0;color:#475467}code{font-size:13px}";

fn page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>{}</title><style>{STYLE}</style></head><body><header><a href=\"/\">Molly · local runs</a> <span class=\"muted\">read-only</span></header><main>{body}</main></body></html>",
        escape(title)
    )
}

/// The run list as HTML.
#[must_use]
pub fn index_html(runs: &[Value]) -> String {
    let mut body = String::from(
        "<h1>Runs</h1><p class=\"muted\">Persisted runs on this machine, newest first. Every value is read from saved state and receipts.</p><div class=\"card\"><table><tr><th>Run</th><th>Task</th><th>Status</th><th>Verdict</th><th>Attempts</th></tr>",
    );
    for run in runs {
        let id = run["run_id"].as_str().unwrap_or_default();
        let _ = write!(
            body,
            "<tr><td><a href=\"/runs/{0}\"><code>{0}</code></a></td><td>{1}</td><td>{2}</td><td>{3}</td><td>{4}</td></tr>",
            escape(id),
            escape(&plain(&run["title"])),
            escape(&plain(&run["status"])),
            badge(run["verdict"].as_str().unwrap_or("—")),
            escape(&plain(&run["attempts"])),
        );
    }
    if runs.is_empty() {
        body.push_str("<tr><td colspan=\"5\" class=\"muted\">No runs yet. Start one with <code>molly-core run</code>.</td></tr>");
    }
    body.push_str("</table></div>");
    page("Molly runs", &body)
}

/// One run as HTML.
#[must_use]
pub fn run_html(view: &Value) -> String {
    let id = view["run_id"].as_str().unwrap_or_default();
    let result = &view["result"];
    let stages = &view["stages"];
    let task = &stages["task"];
    let mut body = String::new();
    let _ = write!(
        body,
        "<h1>{} {}</h1><p class=\"muted\"><code>{}</code> · {} · {} attempt(s), {} failed · {} model request(s) · {}+{} tokens · {} ms · epoch {}</p>",
        escape(&plain(&task["title"])),
        badge(result["verdict"].as_str().unwrap_or("—")),
        escape(id),
        escape(&plain(&view["status"])),
        escape(&plain(&result["attempts"])),
        escape(&plain(&result["failed_attempts"])),
        escape(&plain(&result["model_requests"])),
        escape(&plain(&result["prompt_tokens"])),
        escape(&plain(&result["completion_tokens"])),
        escape(&plain(&result["wall_ms"])),
        escape(&plain(&result["epoch"])),
    );

    let _ = write!(
        body,
        "<div class=\"card\"><h2><span class=\"step\">1</span>Task</h2><p>{}</p><table><tr><th>Workflow</th><td>{}</td></tr><tr><th>Frozen base</th><td><code>{}</code></td></tr><tr><th>Acceptance</th><td>{}</td></tr><tr><th>Authorized files</th><td><code>{}</code></td></tr><tr><th>Protected</th><td><code>{}</code></td></tr></table></div>",
        escape(&plain(&task["description"])),
        escape(&plain(&task["workflow"])),
        escape(&plain(&task["base"])),
        escape(&plain(&task["acceptance"])),
        escape(&plain(&task["authorized_files"])),
        escape(&plain(&task["protected"])),
    );

    let retrieval = &stages["retrieval"];
    let _ = write!(
        body,
        "<div class=\"card\"><h2><span class=\"step\">2</span>Retrieval</h2><p class=\"muted\">Strategy {} · {} item(s) packed, {} dropped</p><table>",
        escape(&plain(&retrieval["strategy"])),
        escape(&plain(&retrieval["packed"]["items"])),
        escape(&plain(&retrieval["packed"]["dropped"])),
    );
    for item in retrieval["items"].as_array().into_iter().flatten() {
        let _ = write!(
            body,
            "<tr><td><code>{}</code></td><td>{}</td><td class=\"muted\">{} bytes</td></tr>",
            escape(&plain(&item["path"])),
            escape(&plain(&item["reason"])),
            escape(&plain(&item["bytes"])),
        );
    }
    body.push_str("</table></div>");

    body.push_str("<div class=\"card\"><h2><span class=\"step\">3</span>Model attempts</h2>");
    for attempt in stages["model"]["attempts"].as_array().into_iter().flatten() {
        let _ = write!(
            body,
            "<p><b>Attempt {}</b> · {} · <code>{}</code> · {}+{} tokens · {} ms{}</p><pre>{}</pre>",
            escape(&plain(&attempt["attempt"])),
            escape(&plain(&attempt["stage"])),
            escape(&plain(&attempt["model"])),
            escape(&plain(&attempt["prompt_tokens"])),
            escape(&plain(&attempt["completion_tokens"])),
            escape(&plain(&attempt["request_ms"])),
            attempt["error"]
                .as_str()
                .map_or(String::new(), |error| format!(
                    " · <span class=\"badge fail\">{}</span>",
                    escape(error)
                )),
            escape(&plain(&attempt["response"])),
        );
    }
    for lost in stages["model"]["interrupted"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let _ = write!(
            body,
            "<p class=\"muted\">Attempt {} was interrupted in epoch {}: {}</p>",
            escape(&plain(&lost["attempt"])),
            escape(&plain(&lost["epoch"])),
            escape(&plain(&lost["note"])),
        );
    }
    body.push_str("</div>");

    for check in stages["patch_and_verdict"].as_array().into_iter().flatten() {
        let stats = &check["diff_stats"];
        let _ = write!(
            body,
            "<div class=\"card\"><h2><span class=\"step\">4</span>Patch, attempt {}</h2><p class=\"muted\"><code>{}</code> · +{} −{} · diff sha256 <code>{}</code></p><pre>{}</pre></div>",
            escape(&plain(&check["attempt"])),
            escape(&plain(&stats["files"])),
            escape(&plain(&stats["added"])),
            escape(&plain(&stats["removed"])),
            escape(
                &plain(&check["diff_sha256"])
                    .chars()
                    .take(16)
                    .collect::<String>()
            ),
            escape(&plain(&check["diff"])),
        );
        let _ = write!(
            body,
            "<div class=\"card\"><h2><span class=\"step\">5</span>Independent verdict, attempt {} {}</h2><p class=\"muted\">Run by <code>molly-core verify</code> in its own process and fresh workspace.</p><table>",
            escape(&plain(&check["attempt"])),
            badge(check["outcome"].as_str().unwrap_or("—")),
        );
        for row in check["checks"].as_array().into_iter().flatten() {
            let _ = write!(
                body,
                "<tr><td><code>{}</code></td><td>{}</td></tr>",
                escape(&plain(&row["check"])),
                badge(&plain(&row["result"]).to_ascii_uppercase()),
            );
        }
        let _ = write!(
            body,
            "</table><p><b>Protected tests confirmed:</b> {}</p><p><b>Blockers:</b> {}</p><p class=\"muted\"><b>Stated limits:</b> {}</p>",
            escape(&plain(&check["protected_tests_confirmed"])),
            escape(&listed(&check["blockers"])),
            escape(&listed(&check["uncertainty"])),
        );
        for command in check["commands"].as_array().into_iter().flatten() {
            let _ = write!(
                body,
                "<p class=\"muted\"><code>{}</code> exit {} in {} ms</p>",
                escape(&plain(&command["cmd"]).replace(", ", " ")),
                escape(&plain(&command["exit_code"])),
                escape(&plain(&command["duration_ms"])),
            );
        }
        body.push_str("</div>");
    }

    body.push_str("<div class=\"card\"><h2>Checkpoint timeline</h2><table><tr><th>#</th><th>Epoch</th><th>+ms</th><th>Event</th></tr>");
    for line in view["timeline"].as_array().into_iter().flatten() {
        let _ = write!(
            body,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td><code>{}</code></td></tr>",
            escape(&plain(&line["seq"])),
            escape(&plain(&line["epoch"])),
            escape(&plain(&line["t_ms"])),
            escape(&plain(&line["event"])),
        );
    }
    body.push_str("</table></div>");

    let evidence = &view["evidence"];
    let _ = write!(
        body,
        "<div class=\"card\"><h2>Evidence</h2><p class=\"muted\"><code>{}</code>{}</p><table>",
        escape(&plain(&evidence["dir"])),
        if evidence["present"] == true {
            ""
        } else {
            " (not found)"
        },
    );
    for file in evidence["files"].as_array().into_iter().flatten() {
        let _ = write!(
            body,
            "<tr><td><code>{}</code></td><td class=\"muted\"><code>{}</code></td></tr>",
            escape(&plain(&file["file"])),
            escape(&plain(&file["sha256"]).chars().take(16).collect::<String>()),
        );
    }
    body.push_str("</table></div>");

    page(&format!("Molly run {id}"), &body)
}

/// A terminal summary of one run, for demos and `molly-core show`.
#[must_use]
pub fn run_text(view: &Value) -> String {
    let result = &view["result"];
    let stages = &view["stages"];
    let task = &stages["task"];
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Molly run {}  {}  ({} attempt(s), {} failed, {}+{} tokens, {} ms)",
        plain(&view["run_id"]),
        plain(&result["verdict"]),
        plain(&result["attempts"]),
        plain(&result["failed_attempts"]),
        plain(&result["prompt_tokens"]),
        plain(&result["completion_tokens"]),
        plain(&result["wall_ms"]),
    );
    let _ = writeln!(out, "  1 Task       {}", plain(&task["title"]));
    let _ = writeln!(
        out,
        "               authorized {} · protected {} · base {}",
        plain(&task["authorized_files"]),
        plain(&task["protected"]),
        plain(&task["base"]).chars().take(12).collect::<String>()
    );
    let retrieval = &stages["retrieval"];
    let items: Vec<String> = retrieval["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| plain(&item["path"]))
        .collect();
    let _ = writeln!(
        out,
        "  2 Retrieval  {} item(s): {}",
        plain(&retrieval["packed"]["items"]),
        if items.is_empty() {
            "—".to_owned()
        } else {
            items.join(", ")
        }
    );
    for attempt in stages["model"]["attempts"].as_array().into_iter().flatten() {
        let _ = writeln!(
            out,
            "  3 Model      attempt {} {} · {} · {}+{} tokens · {} ms{}",
            plain(&attempt["attempt"]),
            plain(&attempt["stage"]),
            plain(&attempt["model"]),
            plain(&attempt["prompt_tokens"]),
            plain(&attempt["completion_tokens"]),
            plain(&attempt["request_ms"]),
            attempt["error"]
                .as_str()
                .map_or(String::new(), |error| format!(" · error: {error}")),
        );
    }
    for check in stages["patch_and_verdict"].as_array().into_iter().flatten() {
        let stats = &check["diff_stats"];
        let _ = writeln!(
            out,
            "  4 Patch      attempt {}: {} (+{} −{})",
            plain(&check["attempt"]),
            plain(&stats["files"]),
            plain(&stats["added"]),
            plain(&stats["removed"]),
        );
        let _ = writeln!(
            out,
            "  5 Verifier   {} · protected tests confirmed: {}{}",
            plain(&check["outcome"]),
            plain(&check["protected_tests_confirmed"]),
            check["blockers"]
                .as_array()
                .filter(|blockers| !blockers.is_empty())
                .map_or(String::new(), |blockers| format!(
                    " · blockers: {}",
                    plain(&Value::Array(blockers.clone()))
                )),
        );
    }
    let _ = writeln!(
        out,
        "  Evidence     {} ({} file(s))",
        plain(&view["evidence"]["dir"]),
        view["evidence"]["files"].as_array().map_or(0, Vec::len)
    );
    out
}

/// The loopback check for `--addr`.
#[must_use]
pub fn loopback(address: &str) -> Option<IpAddr> {
    address.parse::<IpAddr>().ok().filter(IpAddr::is_loopback)
}

fn host_is_loopback(host: &str) -> bool {
    let name = if let Some(bracketed) = host.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or_default()
    } else {
        host.rsplit_once(':').map_or(host, |(name, _)| name)
    };
    name.eq_ignore_ascii_case("localhost") || loopback(name).is_some()
}

fn respond(stream: &mut TcpStream, status: &str, kind: &str, body: &[u8], head_only: bool) {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    if !head_only {
        let _ = stream.write_all(body);
    }
}

/// Read one header or request line, refusing it once it exceeds `max` bytes
/// rather than buffering the rest first.
fn read_line_capped(reader: &mut impl BufRead, max: usize) -> Option<String> {
    let mut line = String::new();
    let mut limited = reader.take(u64::try_from(max).ok()?.saturating_add(1));
    match limited.read_line(&mut line) {
        Ok(0) => None,
        Ok(_) if line.len() > max => None,
        Ok(_) => Some(line),
        Err(_) => None,
    }
}

fn remaining_timeout(started: Instant, deadline: Duration) -> Option<Duration> {
    let remaining = deadline.saturating_sub(started.elapsed());
    if remaining.is_zero() {
        None
    } else {
        Some(remaining)
    }
}

/// Answer one HTTP request.
pub fn handle(mut stream: TcpStream, sources: &Sources) {
    const HEADER_DEADLINE: Duration = Duration::from_secs(5);
    let started = Instant::now();
    let _ = stream.set_read_timeout(Some(HEADER_DEADLINE));
    let Ok(clone) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(clone);
    let Some(request_line) = read_line_capped(&mut reader, 2048) else {
        return;
    };
    let mut host = String::new();
    let mut seen_host = false;
    let mut duplicate_host = false;
    for _ in 0..100 {
        let Some(timeout) = remaining_timeout(started, HEADER_DEADLINE) else {
            return;
        };
        let _ = stream.set_read_timeout(Some(timeout));
        let Some(line) = read_line_capped(&mut reader, 2048) else {
            return;
        };
        if line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("host")
        {
            if seen_host {
                duplicate_host = true;
            } else {
                value.trim().clone_into(&mut host);
                seen_host = true;
            }
        }
    }

    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();
    let path = target.split(['?', '#']).next().unwrap_or_default();
    let head_only = method == "HEAD";
    const HTML: &str = "text/html; charset=utf-8";
    const JSON: &str = "application/json";

    if method != "GET" && !head_only {
        respond(
            &mut stream,
            "405 Method Not Allowed",
            "text/plain",
            b"read-only\n",
            false,
        );
        return;
    }
    if duplicate_host {
        respond(
            &mut stream,
            "400 Bad Request",
            "text/plain",
            b"duplicate host\n",
            false,
        );
        return;
    }
    if !host_is_loopback(&host) {
        respond(
            &mut stream,
            "403 Forbidden",
            "text/plain",
            b"loopback hosts only\n",
            false,
        );
        return;
    }

    match path {
        "/" => {
            let scrubbed = Scrubber::new(sources).value(&Value::Array(list_runs(sources)));
            let runs = match &scrubbed {
                Value::Array(runs) => runs.as_slice(),
                _ => &[],
            };
            respond(
                &mut stream,
                "200 OK",
                HTML,
                index_html(runs).as_bytes(),
                head_only,
            )
        }
        "/api/runs" => {
            let runs = Scrubber::new(sources).value(&Value::Array(list_runs(sources)));
            respond(
                &mut stream,
                "200 OK",
                JSON,
                runs.to_string().as_bytes(),
                head_only,
            );
        }
        "/healthz" => respond(&mut stream, "200 OK", "text/plain", b"ok\n", head_only),
        _ => {
            let (id, api) = if let Some(id) = path.strip_prefix("/api/runs/") {
                (id, true)
            } else if let Some(id) = path.strip_prefix("/runs/") {
                (id, false)
            } else {
                respond(
                    &mut stream,
                    "404 Not Found",
                    "text/plain",
                    b"not found\n",
                    head_only,
                );
                return;
            };
            match run_view(sources, id.trim_end_matches('/')) {
                Some(view) if api => respond(
                    &mut stream,
                    "200 OK",
                    JSON,
                    view.to_string().as_bytes(),
                    head_only,
                ),
                Some(view) => respond(
                    &mut stream,
                    "200 OK",
                    HTML,
                    run_html(&view).as_bytes(),
                    head_only,
                ),
                None => respond(
                    &mut stream,
                    "404 Not Found",
                    "text/plain",
                    b"no such run\n",
                    head_only,
                ),
            }
        }
    }
}

/// Serve until killed. Prints the URL first, so a caller can read the chosen port.
///
/// # Errors
///
/// Returns the bind error.
pub fn serve(address: SocketAddr, sources: &Sources) -> std::io::Result<()> {
    let listener = TcpListener::bind(address)?;
    let bound = listener.local_addr()?;
    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "Serving Molly runs read-only at http://{bound}/");
    let _ = stdout.flush();

    for stream in listener.incoming().flatten() {
        let sources = sources.clone();
        std::thread::spawn(move || handle(stream, &sources));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_addresses_and_hosts_are_accepted() {
        assert!(loopback("127.0.0.1").is_some());
        assert!(loopback("::1").is_some());
        assert!(loopback("0.0.0.0").is_none());
        assert!(loopback("192.168.1.2").is_none());
        assert!(host_is_loopback("127.0.0.1:8765"));
        assert!(host_is_loopback("localhost:8765"));
        assert!(host_is_loopback("[::1]:8765"));
        assert!(!host_is_loopback("evil.example:8765"));
        assert!(!host_is_loopback(""));
    }

    #[test]
    fn html_is_escaped() {
        assert_eq!(escape("<script>\"&'"), "&lt;script&gt;&quot;&amp;&#39;");
    }

    #[test]
    fn unknown_local_paths_are_scrubbed() {
        let scrub = Scrubber::new(&Sources {
            state: PathBuf::from("/nonexistent-state"),
            evidence: PathBuf::from("/nonexistent-evidence"),
        });
        let text = scrub.text("at /Users/someone/x/y.rs and /var/folders/ab/cd/T/z (fine)");
        assert!(!text.contains("/Users/"), "{text}");
        assert!(!text.contains("/var/folders/"), "{text}");
        assert!(
            scrub
                .text("/nonexistent-state/run-1")
                .starts_with("<state>")
        );
    }

    #[test]
    fn run_ids_cannot_escape_the_state_root() {
        let sources = Sources {
            state: PathBuf::from("/nonexistent-state"),
            evidence: PathBuf::from("/nonexistent-evidence"),
        };
        assert!(run_view(&sources, "../etc").is_none());
        assert!(run_view(&sources, "a/b").is_none());
        assert!(run_view(&sources, "").is_none());
    }

    fn scratch(label: &str) -> (Sources, PathBuf) {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let root = std::env::temp_dir().join(format!(
            "molly-dash-unit-{label}-{}-{nanos}",
            std::process::id()
        ));
        let state = root.join("state");
        std::fs::create_dir_all(&state).expect("state");
        (
            Sources {
                state,
                evidence: root.join("evidence"),
            },
            root,
        )
    }

    fn plant_run(dir: &std::path::Path, status: &str) {
        std::fs::create_dir_all(dir).expect("run dir");
        std::fs::write(
            dir.join("run.json"),
            format!(
                "{{\"status\":\"{status}\",\"concluded\":true,\"created_at_ms\":1,\"result\":{{\"verdict\":\"PASS\",\"attempts\":1}}}}"
            ),
        )
        .expect("run.json");
    }

    #[test]
    fn list_runs_skips_symlinks_and_matches_ids_case_sensitively() {
        let (sources, root) = scratch("case");
        plant_run(&sources.state.join("good-run"), "ok");
        plant_run(&sources.state.join("UPPER"), "folded");
        std::os::unix::fs::symlink(
            sources.state.join("good-run"),
            sources.state.join("r-symlink"),
        )
        .expect("symlink");

        let listed = list_runs(&sources);
        let ids: Vec<&str> = listed
            .iter()
            .filter_map(|run| run["run_id"].as_str())
            .collect();
        assert_eq!(ids, ["good-run"], "{ids:?}");
        assert!(run_view(&sources, "good-run").is_some());
        assert!(
            run_view(&sources, "r-symlink").is_none(),
            "a symlinked run dir must not be opened"
        );
        assert!(
            run_view(&sources, "upper").is_none(),
            "upper must not open UPPER on a case-insensitive filesystem"
        );
        assert!(run_view(&sources, "UPPER").is_none());
        let _ = std::fs::remove_dir_all(root);
    }
}
