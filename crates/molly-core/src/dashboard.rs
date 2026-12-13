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

use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use molly_redaction::{EnvPair, Redactor, WorkspaceEnv};
use serde_json::Value;

use crate::runs;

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
            let scrubbed = Scrubber::new(sources).value(&Value::Array(runs::list_runs(sources)));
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
            let runs = Scrubber::new(sources).value(&Value::Array(runs::list_runs(sources)));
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
}
