//! A local, read-only view of persisted Molly runs (MME-9527, first slice).
//!
//! `molly-core serve` lists the runs under a state root and shows one run's stages: the
//! task, retrieval, model attempts, the patch and the independent verdict, with the
//! timeline and the evidence files. Everything comes from the run's `journal.jsonl`, its
//! frozen `task.json` and `workflow.yaml`, and its evidence bundle. Nothing is invented
//! from agent messages, and nothing is written.
//!
//! It binds a loopback address only, answers GET and HEAD only, refuses a Host header
//! that is not loopback, never reads `lease.json`, and scrubs local paths and secrets
//! from everything it shows. This is not MME-9527's revision-bound recovery proof.
//!
//! Eight threads answer the connections, and every client has five seconds to send its
//! request and five to take the answer.

use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use molly_redaction::Redactor;
use serde_json::Value;

use crate::runs;

mod request;
use request::{Refusal, Request};

/// How many connections are answered at the same time; the system keeps the others waiting.
const THREADS: usize = 8;

/// How long a client has to send its request, and then again to take the answer.
const DEADLINE: Duration = Duration::from_secs(5);

/// An answer is written in pieces of this size, because one long write to a client that
/// takes a little at a time goes on after its timeout.
const PIECE: usize = 16 * 1024;

const HTML: &str = "text/html; charset=utf-8";
const JSON: &str = "application/json";
const TEXT: &str = "text/plain";

/// Where the dashboard reads from.
#[derive(Debug, Clone)]
pub struct Sources {
    pub state: PathBuf,
    pub evidence: PathBuf,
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

/// The line about the files of a run that are there and could not be read; `None` when there is none.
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

/// The same line as a badge for a page, or nothing.
fn unreadable_badge(run: &Value) -> String {
    let Some(line) = could_not_read(run) else {
        return String::new();
    };
    format!("<p class=\"badge warn\">{}</p>", escape(&line))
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
        "<h1>Runs</h1><p class=\"muted\">Persisted runs on this machine, newest first. Every value comes from a run's journal and evidence.</p><div class=\"card\"><table><tr><th>Run</th><th>Task</th><th>Status</th><th>Verdict</th><th>Attempts</th></tr>",
    );
    for run in runs {
        let id = run["run_id"].as_str().unwrap_or_default();
        let title = escape(&plain(&run["title"]));
        let unreadable = unreadable_badge(run);
        let _ = write!(
            body,
            "<tr><td><a href=\"/runs/{0}\"><code>{0}</code></a></td><td>{1}{2}</td><td>{3}</td><td>{4}</td><td>{5}</td></tr>",
            escape(id),
            title,
            unreadable,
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
        "<h1>{} {}</h1><p class=\"muted\"><code>{}</code> · {} · {} attempt(s), {} failed · {} model request(s) · {}+{} tokens · {} ms · epoch {}</p>{}",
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
        unreadable_badge(view),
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
    /// The status line and the headers, up to and with the empty line.
    fn header(&self) -> String {
        format!(
            "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
            self.status,
            self.kind,
            self.body.len(),
        )
    }
}

/// The page, the JSON or the 404 for one path.
fn answer(path: &str, sources: &Sources) -> Answer {
    let ok = |kind: &'static str, body: String| Answer {
        status: "200 OK",
        kind,
        body,
    };
    let not_found = |text: &'static str| Answer {
        status: "404 Not Found",
        kind: TEXT,
        body: text.to_owned(),
    };
    if path == "/healthz" {
        return ok(TEXT, "ok\n".to_owned());
    }
    if path == "/" || path == "/api/runs" {
        let scrubbed = Scrubber::new(sources).value(&Value::Array(runs::list_runs(sources)));
        return if path == "/api/runs" {
            ok(JSON, scrubbed.to_string())
        } else {
            ok(
                HTML,
                index_html(scrubbed.as_array().map_or(&[], Vec::as_slice)),
            )
        };
    }

    let (id, json) = if let Some(id) = path.strip_prefix("/api/runs/") {
        (id, true)
    } else if let Some(id) = path.strip_prefix("/runs/") {
        (id, false)
    } else {
        return not_found("not found\n");
    };

    match run_view(sources, id.trim_end_matches('/')) {
        Some(view) if json => ok(JSON, view.to_string()),
        Some(view) => ok(HTML, run_html(&view)),
        None => not_found("no such run\n"),
    }
}

/// The time from now to `end`, and `None` when it is over.
fn left(end: Instant) -> Option<Duration> {
    let remaining = end.saturating_duration_since(Instant::now());
    (!remaining.is_zero()).then_some(remaining)
}

/// Read until `request::parse` decides. The timeout is set before every read, so a byte
/// that comes gives no more time.
/// `None` when the client stops, a read fails, or the time is over.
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

/// Write `bytes` in pieces of at most `PIECE`, stopping when the deadline passes.
/// `None` when a write fails, writes zero bytes, or the time is over.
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

/// Answer one HTTP request: read it, let `answer` make the page for its path, then write the
/// header and the body. The time to take them begins when the page is made.
fn handle(mut stream: TcpStream, deadline: Duration, answer: impl FnOnce(&str) -> Answer) {
    let Some(result) = read_request(&mut stream, Instant::now() + deadline) else {
        return;
    };
    let (reply, head_only) = match result {
        Ok(request) => (answer(&request.path), request.head_only),
        Err(refusal) => (
            Answer {
                status: refusal.status,
                kind: TEXT,
                body: refusal.text.to_owned(),
            },
            false,
        ),
    };
    let end = Instant::now() + deadline;
    let _ = write_until(&mut stream, reply.header().as_bytes(), end);
    if !head_only {
        let _ = write_until(&mut stream, reply.body.as_bytes(), end);
    }
}

/// Give every connection to `answer`, in a fixed number of threads that each accept in a
/// loop. A panic ends one connection and not a thread; its message still goes to stderr.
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

    answer_all(&listener, |stream| {
        handle(stream, DEADLINE, |path| answer(path, sources));
    });

    Ok(())
}

#[cfg(test)]
mod tests;
