//! Molly's local web control room & dashboard (`molly-core serve`).
//!
//! Loopback-only HTTP server exposing:
//! - `/`                        : Runs & Data Visualizations (verdict donut, tokens, latency, code churn)
//! - `/runs/<id>`               : Process Pipeline DAG, Gantt Waterfall, Conversation-style Step I/O, Ask Model
//! - `/graph`                   : Three-Graph Retrieval & Code Representation Explorer + Live Pack Compiler
//! - `/loop`                    : Agentic Loop Customization Studio (Install / Project / Subset scoped steps)
//! - `/api/runs`, `/api/runs/<id>`, `/api/runs/<id>/qa`, `POST /api/runs/<id>/ask`
//! - `/api/models`
//! - `/api/graph/overview`, `POST /api/graph/index`, `POST /api/graph/pack`
//! - read-only exploration: `POST /api/graph/group`, `/api/graph/neighborhood`, `/api/graph/path`
//! - `/api/loop/steps`, `POST /api/loop/steps`, `PUT/DELETE /api/loop/steps/<id>`, `POST /api/loop/resolve`

use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use molly_redaction::Redactor;
use molly_run::custom_steps::{
    CustomStep, StepHook, StepScopeKind, load_steps, now_ms, render_custom_instructions,
    resolve_steps, save_steps, validate_step,
};
use serde_json::{Value, json};

use crate::runs;

pub mod ask_step;
pub mod graph_api;
mod private_status;
mod request;
pub mod ui;

use request::{Refusal, Request};

/// How many connections are answered at the same time; the system keeps the others waiting.
const THREADS: usize = 8;

/// How long a client has to send its request, and then again to take the answer.
const DEADLINE: Duration = Duration::from_secs(5);

/// Longer write deadline for model Q&A / workspace indexing requests.
const LONG_DEADLINE: Duration = Duration::from_secs(125);

/// An answer is written in pieces of this size, because one long write to a client that
/// takes a little at a time goes on after its timeout.
const PIECE: usize = 16 * 1024;

const HTML: &str = "text/html; charset=utf-8";
const JSON: &str = "application/json";
const TEXT: &str = "text/plain";

/// Where the dashboard reads runs from.
#[derive(Debug, Clone)]
pub struct Sources {
    pub state: PathBuf,
    pub evidence: PathBuf,
}

/// Full configuration for `molly-core serve`.
#[derive(Debug, Clone)]
pub struct ServeConfig {
    pub sources: Sources,
    pub knowledge: PathBuf,
    pub workspace: PathBuf,
    pub ollama_url: String,
    pub private_status: Option<PathBuf>,
}

impl ServeConfig {
    #[must_use]
    pub fn from_sources(sources: Sources) -> Self {
        let knowledge = sources
            .state
            .parent()
            .unwrap_or_else(|| Path::new(".molly"))
            .join("knowledge.sqlite");
        let workspace = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        Self {
            sources,
            knowledge,
            workspace,
            ollama_url: "http://127.0.0.1:11434".to_owned(),
            private_status: None,
        }
    }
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

        Self {
            prefixes,
            redactor: Redactor::of_process(),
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

/// One run's stages, timeline and evidence, scrubbed. `None` when the run does not exist.
#[must_use]
pub fn run_view(sources: &Sources, id: &str) -> Option<Value> {
    let view = runs::run_view(sources, id)?;
    Some(runs::shortened(Scrubber::new(sources).value(&view)))
}

fn plain(value: &Value) -> String {
    match value {
        Value::Null => "—".to_owned(),
        Value::String(text) => text.clone(),
        Value::Array(items) => items.iter().map(plain).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

/// The run list as HTML (with Data Visualizations).
#[must_use]
pub fn index_html(runs: &[Value]) -> String {
    ui::index_html(runs)
}

/// One run as HTML (with Process Visualization, Conversation Step I/O, and Ask Model).
#[must_use]
pub fn run_html(view: &Value) -> String {
    ui::run_html(view)
}

/// One run as plain text for `molly-core show`.
fn could_not_read(run: &Value) -> Option<String> {
    let items = run["unreadable"].as_array()?;
    if items.is_empty() {
        return None;
    }
    let mut line = String::from("Could not read: ");
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            line.push_str(", ");
        }
        line.push_str(&plain(&item["file"]));
        line.push_str(" (");
        line.push_str(&plain(&item["why"]));
        line.push(')');
    }
    Some(line)
}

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
    if let Some(line) = could_not_read(view) {
        let _ = writeln!(out, "  {line}");
    }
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

/// What a client gets for its request: the status, the content type and the body.
struct Answer {
    status: &'static str,
    kind: &'static str,
    body: String,
}

impl Answer {
    fn header(&self) -> String {
        format!(
            "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'self'; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'; img-src 'self' data:\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
            self.status,
            self.kind,
            self.body.len(),
        )
    }
}

fn ok_answer(kind: &'static str, body: String) -> Answer {
    Answer {
        status: "200 OK",
        kind,
        body,
    }
}

fn json_err(status: &'static str, msg: &str) -> Answer {
    Answer {
        status,
        kind: JSON,
        body: json!({"ok": false, "error": msg}).to_string(),
    }
}

fn not_found(text: &'static str) -> Answer {
    Answer {
        status: "404 Not Found",
        kind: TEXT,
        body: text.to_owned(),
    }
}

fn parse_json_body(body: &[u8]) -> Result<Value, Answer> {
    serde_json::from_slice(body)
        .map_err(|e| json_err("400 Bad Request", &format!("Invalid JSON: {e}")))
}

fn parse_hook(s: &str) -> StepHook {
    match s {
        "during_implement" => StepHook::DuringImplement,
        "after_verify" => StepHook::AfterVerify,
        "before_repair" => StepHook::BeforeRepair,
        "custom_stage" => StepHook::CustomStage,
        _ => StepHook::BeforeImplement,
    }
}

fn parse_scope(s: &str) -> StepScopeKind {
    match s {
        "project" => StepScopeKind::Project,
        "subset" => StepScopeKind::Subset,
        _ => StepScopeKind::Install,
    }
}

/// Route a parsed HTTP request against `ServeConfig`.
fn answer_request(req: &Request, config: &ServeConfig) -> Answer {
    let sources = &config.sources;
    let path = req.path.as_str();
    let method = req.method.as_str();

    if path == "/healthz" {
        return ok_answer(TEXT, "ok\n".to_owned());
    }

    // A status-only listener cannot reach run, model, or mutation endpoints.
    if let Some(manifest) = config.private_status.as_deref() {
        return private_status::answer(method, path, manifest);
    }

    // HTML UI pages
    if method == "GET" || method == "HEAD" {
        if path == "/" {
            let scrubbed =
                Scrubber::new(sources).value(&Value::Array(runs::list_runs_enriched(sources)));
            return ok_answer(
                HTML,
                index_html(scrubbed.as_array().map_or(&[], Vec::as_slice)),
            );
        }
        if let Some(asset_name) = path.strip_prefix("/assets/") {
            if let Some((ct, body)) = ui::asset(asset_name) {
                return ok_answer(ct, body.to_owned());
            }
            return not_found("asset not found");
        }
        if path == "/graph" {
            let overview = graph_api::overview(&config.knowledge, None, 120);
            return ok_answer(
                HTML,
                ui::graph_html(
                    &config.workspace.display().to_string(),
                    &config.knowledge.display().to_string(),
                    &overview,
                ),
            );
        }
        if path == "/loop" {
            let steps = load_steps(&sources.state).unwrap_or_default();
            return ok_answer(HTML, ui::loop_studio_html(&json!(steps)));
        }
        if path == "/api/runs" {
            let scrubbed =
                Scrubber::new(sources).value(&Value::Array(runs::list_runs_enriched(sources)));
            return ok_answer(JSON, scrubbed.to_string());
        }
        if path == "/api/models" {
            return ok_answer(JSON, ask_step::list_models(&config.ollama_url).to_string());
        }
        if path == "/api/graph/overview" {
            return ok_answer(
                JSON,
                graph_api::overview(&config.knowledge, None, 120).to_string(),
            );
        }
        if path == "/api/loop/steps" {
            return match load_steps(&sources.state) {
                Ok(steps) => ok_answer(JSON, json!({"ok": true, "steps": steps}).to_string()),
                Err(e) => json_err("500 Internal Server Error", &e),
            };
        }
        if let Some(rest) = path.strip_prefix("/api/runs/") {
            if let Some(run_id) = rest.strip_suffix("/qa") {
                let turns = ask_step::list_qa(&sources.state, run_id.trim_end_matches('/'));
                return ok_answer(JSON, json!({"ok": true, "turns": turns}).to_string());
            }
            return match run_view(sources, rest.trim_end_matches('/')) {
                Some(view) => ok_answer(JSON, view.to_string()),
                None => not_found("no such run\n"),
            };
        }
        if let Some(id) = path.strip_prefix("/runs/") {
            return match run_view(sources, id.trim_end_matches('/')) {
                Some(view) => ok_answer(HTML, run_html(&view)),
                None => not_found("no such run\n"),
            };
        }
        return not_found("not found\n");
    }

    // Mutating JSON API endpoints (POST / PUT / DELETE)
    if method == "POST" && path == "/api/graph/node-source" {
        let body = match parse_json_body(&req.body) {
            Ok(v) => v,
            Err(a) => return a,
        };
        let node_id = body["node_id"].as_str().unwrap_or_default();
        let expected_revision = body["expected_revision"].as_str();
        let expected_sha256 = body["expected_sha256"].as_str();
        let line_start = body["line_start"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok());
        let line_end = body["line_end"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok());
        return match graph_api::node_source(
            &config.knowledge,
            node_id,
            expected_revision,
            expected_sha256,
            line_start,
            line_end,
        ) {
            Ok(val) => ok_answer(JSON, val.to_string()),
            Err(e) => json_err("400 Bad Request", &e),
        };
    }

    // Read-only graph exploration. These POST routes carry JSON parameters and never write.
    for (route, explore) in [
        (
            "/api/graph/group",
            graph_api::group_detail as fn(&Path, &Value) -> Result<Value, String>,
        ),
        ("/api/graph/neighborhood", graph_api::neighborhood),
        ("/api/graph/path", graph_api::find_path),
    ] {
        if method == "POST" && path == route {
            let body = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(a) => return a,
            };
            return match explore(&config.knowledge, &body) {
                Ok(val) => ok_answer(JSON, val.to_string()),
                Err(e) => json_err("400 Bad Request", &e),
            };
        }
    }

    if method == "POST" && path == "/api/graph/index-framework-docs" {
        let body = match parse_json_body(&req.body) {
            Ok(v) => v,
            Err(a) => return a,
        };
        let dir = match graph_api::resolve_within_workspace(
            &config.workspace,
            body["workspace_dir"].as_str(),
        ) {
            Ok(p) => p,
            Err(e) => return json_err("400 Bad Request", &e),
        };
        let docs_req = body["docs_dir"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let docs_dir = match docs_req {
            Some(req_docs) => {
                match graph_api::resolve_within_workspace(&config.workspace, Some(req_docs)) {
                    Ok(p) => p,
                    Err(e) => return json_err("400 Bad Request", &e),
                }
            }
            None => dir.join("docs"),
        };
        let ws_id = body["workspace_id"].as_str().unwrap_or("molly");
        let pkg = body["package_name"].as_str().unwrap_or("");
        return match graph_api::index_framework_docs_from_ui(
            &config.knowledge,
            &dir,
            ws_id,
            pkg,
            &docs_dir,
        ) {
            Ok(val) => ok_answer(JSON, val.to_string()),
            Err(e) => json_err("400 Bad Request", &e),
        };
    }

    if method == "POST" && path == "/api/graph/index-work-graph" {
        let body = match parse_json_body(&req.body) {
            Ok(v) => v,
            Err(a) => return a,
        };
        let dir = match graph_api::resolve_within_workspace(
            &config.workspace,
            body["workspace_dir"].as_str(),
        ) {
            Ok(p) => p,
            Err(e) => return json_err("400 Bad Request", &e),
        };
        let ws_id = body["workspace_id"].as_str().unwrap_or("molly");
        return match graph_api::index_work_graph_from_ui(&config.knowledge, sources, &dir, ws_id) {
            Ok(val) => ok_answer(JSON, val.to_string()),
            Err(e) => json_err("400 Bad Request", &e),
        };
    }

    if method == "POST" && path == "/api/graph/index" {
        let body = match parse_json_body(&req.body) {
            Ok(v) => v,
            Err(a) => return a,
        };
        let dir = match graph_api::resolve_within_workspace(
            &config.workspace,
            body["workspace_dir"].as_str(),
        ) {
            Ok(p) => p,
            Err(e) => return json_err("400 Bad Request", &e),
        };
        let ws_id = body["workspace_id"].as_str().unwrap_or("");
        return match graph_api::index_workspace(&config.knowledge, &dir, ws_id) {
            Ok(val) => ok_answer(JSON, val.to_string()),
            Err(e) => json_err("400 Bad Request", &e),
        };
    }

    if method == "POST" && path == "/api/graph/pack" {
        let body = match parse_json_body(&req.body) {
            Ok(v) => v,
            Err(a) => return a,
        };
        return match graph_api::compile_pack(&config.knowledge, &body) {
            Ok(val) => ok_answer(JSON, val.to_string()),
            Err(e) => json_err("400 Bad Request", &e),
        };
    }

    if method == "POST" && path == "/api/loop/steps" {
        let body = match parse_json_body(&req.body) {
            Ok(v) => v,
            Err(a) => return a,
        };
        let mut steps = match load_steps(&sources.state) {
            Ok(s) => s,
            Err(e) => return json_err("500 Internal Server Error", &e),
        };
        let now = now_ms();
        let next_order = steps.iter().map(|s| s.order).max().map_or(0, |m| m + 1);
        let step = CustomStep {
            id: format!("step-{now}-{}", steps.len() + 1),
            name: body["name"].as_str().unwrap_or_default().trim().to_owned(),
            enabled: body["enabled"].as_bool().unwrap_or(true),
            order: body["order"]
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(next_order),
            hook: parse_hook(body["hook"].as_str().unwrap_or("before_implement")),
            scope_kind: parse_scope(body["scope_kind"].as_str().unwrap_or("install")),
            scope_value: body["scope_value"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .to_owned(),
            instructions: body["instructions"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .to_owned(),
            model: body["model"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            created_at_ms: now,
            updated_at_ms: now,
        };
        if let Err(e) = validate_step(&step) {
            return json_err("400 Bad Request", &e);
        }
        steps.push(step.clone());
        return match save_steps(&sources.state, &steps) {
            Ok(()) => ok_answer(
                JSON,
                json!({"ok": true, "step": step, "steps": steps}).to_string(),
            ),
            Err(e) => json_err("500 Internal Server Error", &e),
        };
    }

    if let Some(step_id) = path.strip_prefix("/api/loop/steps/") {
        let step_id = step_id.trim_end_matches('/');
        let mut steps = match load_steps(&sources.state) {
            Ok(s) => s,
            Err(e) => return json_err("500 Internal Server Error", &e),
        };
        if method == "PUT" {
            let body = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(a) => return a,
            };
            let Some(existing) = steps.iter_mut().find(|s| s.id == step_id) else {
                return json_err("404 Not Found", "Step not found.");
            };
            if let Some(name) = body["name"].as_str() {
                existing.name = name.trim().to_owned();
            }
            if let Some(en) = body["enabled"].as_bool() {
                existing.enabled = en;
            }
            if let Some(ord) = body["order"].as_i64().and_then(|v| i32::try_from(v).ok()) {
                existing.order = ord;
            }
            if let Some(hook) = body["hook"].as_str() {
                existing.hook = parse_hook(hook);
            }
            if let Some(sk) = body["scope_kind"].as_str() {
                existing.scope_kind = parse_scope(sk);
            }
            if let Some(sv) = body["scope_value"].as_str() {
                existing.scope_value = sv.trim().to_owned();
            }
            if let Some(instr) = body["instructions"].as_str() {
                existing.instructions = instr.trim().to_owned();
            }
            if body.get("model").is_some() {
                existing.model = body["model"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
            }
            existing.updated_at_ms = now_ms();
            let updated = existing.clone();
            if let Err(e) = validate_step(&updated) {
                return json_err("400 Bad Request", &e);
            }
            return match save_steps(&sources.state, &steps) {
                Ok(()) => ok_answer(
                    JSON,
                    json!({"ok": true, "step": updated, "steps": steps}).to_string(),
                ),
                Err(e) => json_err("500 Internal Server Error", &e),
            };
        }
        if method == "DELETE" {
            let before = steps.len();
            steps.retain(|s| s.id != step_id);
            if steps.len() == before {
                return json_err("404 Not Found", "Step not found.");
            }
            return match save_steps(&sources.state, &steps) {
                Ok(()) => ok_answer(JSON, json!({"ok": true, "steps": steps}).to_string()),
                Err(e) => json_err("500 Internal Server Error", &e),
            };
        }
    }

    if method == "POST" && path == "/api/loop/resolve" {
        let body = match parse_json_body(&req.body) {
            Ok(v) => v,
            Err(a) => return a,
        };
        let steps = load_steps(&sources.state).unwrap_or_default();
        let project = body["project"].as_str().unwrap_or_default();
        let task_id = body["task_id"].as_str().unwrap_or_default();
        let files: Vec<String> = body["files"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let is_repair = body["is_repair"].as_bool();
        let matched = resolve_steps(&steps, project, task_id, &files, is_repair);
        let rendered = render_custom_instructions(&matched);
        return ok_answer(
            JSON,
            json!({"ok": true, "matched": matched, "rendered": rendered}).to_string(),
        );
    }

    if method == "POST"
        && let Some(rest) = path.strip_prefix("/api/runs/")
        && let Some(run_id) = rest.strip_suffix("/ask")
    {
        let body = match parse_json_body(&req.body) {
            Ok(v) => v,
            Err(a) => return a,
        };
        return match ask_step::ask_about_step(
            sources,
            &config.ollama_url,
            run_id.trim_end_matches('/'),
            &body,
        ) {
            Ok(val) => ok_answer(JSON, val.to_string()),
            Err(e) => json_err("400 Bad Request", &e),
        };
    }

    not_found("not found\n")
}

/// Backwards-compatible GET helper used by existing unit tests.
#[cfg(test)]
fn answer(path: &str, sources: &Sources) -> Answer {
    let config = ServeConfig::from_sources(sources.clone());
    let req = Request {
        method: "GET".to_owned(),
        path: path.to_owned(),
        head_only: false,
        content_length: 0,
        body: Vec::new(),
    };
    answer_request(&req, &config)
}

fn left(end: Instant) -> Option<Duration> {
    let remaining = end.saturating_duration_since(Instant::now());
    (!remaining.is_zero()).then_some(remaining)
}

fn read_request(stream: &mut TcpStream, end: Instant) -> Option<Result<Request, Refusal>> {
    let mut bytes = Vec::new();
    loop {
        let timeout = left(end)?;
        let _ = stream.set_read_timeout(Some(timeout));
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).ok()?;
        if n == 0 {
            return None;
        }
        bytes.extend_from_slice(&buf[..n]);
        if let Some(result) = request::parse(&bytes) {
            return Some(result);
        }
    }
}

fn write_until(stream: &mut TcpStream, mut bytes: &[u8], end: Instant) -> Option<()> {
    while !bytes.is_empty() {
        let timeout = left(end)?;
        let _ = stream.set_write_timeout(Some(timeout));
        let n = stream.write(&bytes[..bytes.len().min(PIECE)]).ok()?;
        if n == 0 {
            return None;
        }
        bytes = &bytes[n..];
    }
    Some(())
}

fn handle_req(mut stream: TcpStream, deadline: Duration, handler: impl FnOnce(&Request) -> Answer) {
    let Some(result) = read_request(&mut stream, Instant::now() + deadline) else {
        return;
    };
    let (reply, head_only, write_deadline) = match result {
        Ok(request) => {
            let is_long = request.method == "POST"
                && (request.path.ends_with("/ask") || request.path == "/api/graph/index");
            let ans = handler(&request);
            (
                ans,
                request.head_only,
                if is_long { LONG_DEADLINE } else { deadline },
            )
        }
        Err(refusal) => (
            Answer {
                status: refusal.status,
                kind: TEXT,
                body: refusal.text.to_owned(),
            },
            false,
            deadline,
        ),
    };
    let end = Instant::now() + write_deadline;
    let _ = write_until(&mut stream, reply.header().as_bytes(), end);
    if !head_only {
        let _ = write_until(&mut stream, reply.body.as_bytes(), end);
    }
}

#[cfg(test)]
fn handle(stream: TcpStream, deadline: Duration, answer_fn: impl FnOnce(&str) -> Answer) {
    handle_req(stream, deadline, |req| answer_fn(&req.path));
}

fn answer_all(listener: &TcpListener, answer: impl Fn(TcpStream) + Sync) {
    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                for stream in listener.incoming().flatten() {
                    let _ = catch_unwind(AssertUnwindSafe(|| answer(stream)));
                }
            });
        }
    });
}

/// Serve until killed using default knowledge/workspace/ollama paths derived from `sources`.
///
/// # Errors
///
/// Returns the bind error.
#[allow(dead_code)]
pub fn serve(address: SocketAddr, sources: &Sources) -> std::io::Result<()> {
    serve_with_config(address, &ServeConfig::from_sources(sources.clone()))
}

/// Serve until killed with explicit `ServeConfig`.
///
/// # Errors
///
/// Returns the bind error.
pub fn serve_with_config(address: SocketAddr, config: &ServeConfig) -> std::io::Result<()> {
    if config.private_status.is_some() && !address.ip().is_loopback() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "private dashboard requires loopback",
        ));
    }
    let listener = TcpListener::bind(address)?;
    let bound = listener.local_addr()?;
    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "Serving Molly Control Room at http://{bound}/");
    let _ = stdout.flush();

    answer_all(&listener, |stream| {
        handle_req(stream, DEADLINE, |req| answer_request(req, config));
    });

    Ok(())
}

#[cfg(test)]
mod tests;
