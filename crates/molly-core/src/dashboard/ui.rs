//! Rich, self-contained HTML + SVG + JS views for Molly's local dashboard.

use std::fmt::Write as _;

use serde_json::Value;

const SHARED_CSS: &str = include_str!("assets/app.css");
const RUNS_JS: &str = include_str!("assets/runs.js");
const RUN_JS: &str = include_str!("assets/run.js");
const GRAPH_JS: &str = include_str!("assets/graph.js");
const LOOP_JS: &str = include_str!("assets/loop.js");

/// Static dashboard asset by filename (/assets/<name>).
#[must_use]
pub fn asset(name: &str) -> Option<(&'static str, &'static str)> {
    match name {
        "app.css" => Some(("text/css; charset=utf-8", SHARED_CSS)),
        "runs.js" => Some(("application/javascript; charset=utf-8", RUNS_JS)),
        "run.js" => Some(("application/javascript; charset=utf-8", RUN_JS)),
        "graph.js" => Some(("application/javascript; charset=utf-8", GRAPH_JS)),
        "loop.js" => Some(("application/javascript; charset=utf-8", LOOP_JS)),
        _ => None,
    }
}

fn could_not_read_line(value: &Value) -> Option<String> {
    let files = value["unreadable"].as_array()?;
    if files.is_empty() {
        return None;
    }
    let parts: Vec<String> = files
        .iter()
        .map(|entry| {
            format!(
                "{} ({})",
                entry["file"].as_str().unwrap_or("?"),
                entry["why"].as_str().unwrap_or("unreadable")
            )
        })
        .collect();
    Some(format!("Could not read: {}", parts.join(", ")))
}

/// Escape HTML special characters so untrusted data is always inert text.
#[must_use]
pub fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn safe_json_script(value: &Value) -> String {
    value
        .to_string()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
}

fn shell_page(title: &str, active_nav: &str, body: &str, script_name: &str) -> String {
    let nav_item = |href: &str, key: &str, label: &str| -> String {
        let cls = if active_nav == key {
            " class=\"active\""
        } else {
            ""
        };
        format!("<a href=\"{href}\"{cls}>{label}</a>")
    };
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>{}</title><link rel=\"stylesheet\" href=\"/assets/app.css\"></head><body>\
         <header class=\"topbar\">\
           <div class=\"brand\"><span class=\"brand-dot\"></span><span>Molly Control Room</span></div>\
           <nav class=\"nav\" aria-label=\"Primary\">{}{}{}</nav>\
           <div id=\"ollama-pill\" class=\"ollama-pill\"><span class=\"dot\"></span><span>Checking Ollama…</span></div>\
         </header>\
         <main class=\"wrap\">{body}</main>\
         <script>\
           (async()=>{{try{{const r=await fetch('/api/models');const d=await r.json();\
             const el=document.getElementById('ollama-pill');\
             if(d.status==='online'){{el.classList.add('online');el.querySelector('span:last-child').textContent='Ollama · '+(d.models||[]).length+' local model(s)';}}\
             else{{el.querySelector('span:last-child').textContent=d.status==='not_allowed'?'Ollama not allowed by MOLLY_PROVIDERS':'Ollama offline';}}\
           }}catch(_){{}}}})();\
         </script>\
         <script src=\"/assets/{script_name}\"></script></body></html>",
        escape_html(title),
        nav_item("/", "runs", "Runs & Analytics"),
        nav_item("/graph", "graph", "Three-Graph & Code"),
        nav_item("/loop", "loop", "Loop Studio"),
    )
}

#[must_use]
pub fn index_html(runs: &[Value]) -> String {
    let total = runs.len();
    let (mut pass, mut fail, mut other) = (0usize, 0usize, 0usize);
    let (mut total_prompt, mut total_completion, mut total_wall, mut wall_count) =
        (0u64, 0u64, 0u64, 0u64);
    let (mut total_added, mut total_removed) = (0u64, 0u64);

    for r in runs {
        match r["verdict"].as_str().unwrap_or("") {
            "PASS" => pass += 1,
            "FAIL" => fail += 1,
            _ => other += 1,
        }
        total_prompt += r["prompt_tokens"].as_u64().unwrap_or(0);
        total_completion += r["completion_tokens"].as_u64().unwrap_or(0);
        if let Some(w) = r["wall_ms"].as_u64() {
            total_wall += w;
            wall_count += 1;
        }
        total_added += r["diff_added"].as_u64().unwrap_or(0);
        total_removed += r["diff_removed"].as_u64().unwrap_or(0);
    }

    let pass_rate = (pass * 100).checked_div(total).unwrap_or(0);
    let avg_wall = total_wall.checked_div(wall_count).unwrap_or(0);

    let mut rows = String::new();
    for r in runs {
        let id = r["run_id"].as_str().unwrap_or_default();
        let title = r["title"].as_str().unwrap_or("Untitled run");
        let status = r["status"].as_str().unwrap_or("—");
        let verdict = r["verdict"].as_str().unwrap_or("—");
        let v_cls = match verdict {
            "PASS" => "pass",
            "FAIL" => "fail",
            "NOT_RUN" | "REVIEW_REQUIRED" => "warn",
            _ => "neutral",
        };
        let attempts = r["attempts"].as_u64().unwrap_or(0);
        let p_tok = r["prompt_tokens"].as_u64().unwrap_or(0);
        let c_tok = r["completion_tokens"].as_u64().unwrap_or(0);
        let wall = r["wall_ms"].as_u64().unwrap_or(0);
        let add = r["diff_added"].as_u64().unwrap_or(0);
        let rem = r["diff_removed"].as_u64().unwrap_or(0);
        let unread_html = could_not_read_line(r)
            .map(|line| {
                format!(
                    "<div class=\"muted\" style=\"font-size:12px;color:var(--accent)\">{}</div>",
                    escape_html(&line)
                )
            })
            .unwrap_or_default();
        let _ = write!(
            rows,
            "<tr data-verdict=\"{v}\" data-status=\"{st}\" data-text=\"{txt}\">               <td><a href=\"/runs/{id_e}\"><code>{id_e}</code></a></td>               <td><a href=\"/runs/{id_e}\">{t_e}</a>{unread_html}</td>               <td><span class=\"badge neutral\">{st}</span></td>               <td><span class=\"badge {v_cls}\">{v}</span></td>               <td>{attempts}</td>               <td><code>{p_tok} + {c_tok}</code></td>               <td><code>{wall} ms</code></td>               <td><span style=\"color:#4ade80\">+{add}</span> / <span style=\"color:#f87171\">-{rem}</span></td>             </tr>",
            id_e = escape_html(id),
            t_e = escape_html(title),
            st = escape_html(status),
            v = escape_html(verdict),
            txt = escape_html(&format!("{id} {title}").to_ascii_lowercase()),
        );
    }
    if runs.is_empty() {
        rows.push_str("<tr><td colspan=\"8\" class=\"muted\">No runs yet. Start one with <code>molly-core run</code>, or explore your codebase in <a href=\"/graph\">Three-Graph &amp; Code</a> and configure steps in <a href=\"/loop\">Loop Studio</a>.</td></tr>");
    }

    let data_json = safe_json_script(&Value::Array(runs.to_vec()));
    let body = format!(
        r#"<div class="space-between">
  <div>
    <h1>Runs &amp; Data Visualizations</h1>
    <p class="subtitle">Persisted Molly runs on this machine, with live token, latency, verdict, and code-churn telemetry.</p>
  </div>
  <div class="row">
    <a class="btn" href="/graph">Explore Three-Graph &amp; Code</a>
    <a class="btn btn-primary" href="/loop">Customize Agentic Loop</a>
  </div>
</div>
<section class="grid grid-4">
  <div class="card"><div class="kpi-label">Total Runs</div><div class="kpi-value">{total}</div><div class="kpi-sub">{pass} pass · {fail} fail · {other} other</div></div>
  <div class="card"><div class="kpi-label">Pass Rate</div><div class="kpi-value" style="color:var(--pass)">{pass_rate}%</div><div class="kpi-sub">Independent verifier verdicts</div></div>
  <div class="card"><div class="kpi-label">Total Tokens</div><div class="kpi-value">{total_tok}</div><div class="kpi-sub">{total_prompt} prompt · {total_completion} completion</div></div>
  <div class="card"><div class="kpi-label">Avg Wall Time &amp; Churn</div><div class="kpi-value">{avg_wall} ms</div><div class="kpi-sub"><span style="color:#4ade80">+{total_added}</span> / <span style="color:#f87171">-{total_removed}</span> lines across runs</div></div>
</section>
<section class="grid grid-2 mt-16">
  <div class="card"><h2>Verdict &amp; Status Distribution</h2><div id="chart-verdicts" class="svg-wrap"></div></div>
  <div class="card"><h2>Token Consumption per Run (Prompt vs Completion)</h2><div id="chart-tokens" class="svg-wrap"></div></div>
  <div class="card"><h2>Wall Time &amp; Attempts per Run</h2><div id="chart-latency" class="svg-wrap"></div></div>
  <div class="card"><h2>Code Churn (+Added / -Removed Lines)</h2><div id="chart-churn" class="svg-wrap"></div></div>
</section>
<section class="card mt-16">
  <div class="space-between">
    <h2>Persisted Runs</h2>
    <div class="row">
      <input id="run-search" type="search" placeholder="Filter by run ID or task…" style="width:240px">
      <select id="verdict-filter" style="width:150px">
        <option value="">All verdicts</option>
      </select>
    </div>
  </div>
  <div class="mt-12" style="overflow-x:auto">
    <table id="runs-table">
      <thead><tr><th>Run</th><th>Task</th><th>Status</th><th>Verdict</th><th>Attempts</th><th>Tokens (P+C)</th><th>Wall</th><th>Churn</th></tr></thead>
      <tbody>{rows}</tbody>
    </table>
  </div>
</section>
<script id="runs-data" type="application/json">{data_json}</script>"#,
        total_tok = total_prompt + total_completion,
    );

    shell_page("Molly · Runs & Analytics", "runs", &body, "runs.js")
}

#[must_use]
pub fn run_html(view: &Value) -> String {
    let id = view["run_id"].as_str().unwrap_or_default();
    let title = view["stages"]["task"]["title"].as_str().unwrap_or("Run");
    let verdict = view["result"]["verdict"].as_str().unwrap_or("—");
    let status = view["status"].as_str().unwrap_or("—");
    let v_cls = match verdict {
        "PASS" => "pass",
        "FAIL" => "fail",
        "NOT_RUN" | "REVIEW_REQUIRED" => "warn",
        _ => "neutral",
    };

    let mut timeline_rows = String::new();
    for line in view["timeline"].as_array().into_iter().flatten() {
        let seq = line["seq"].as_u64().unwrap_or(0);
        let t_ms = line["t_ms"].as_u64().unwrap_or(0);
        let ev = line["event"].as_str().unwrap_or("—");
        timeline_rows.push_str(&format!(
            "<tr><td>{seq}</td><td>{t_ms} ms</td><td><code>{}</code></td></tr>",
            escape_html(ev)
        ));
    }
    let mut confirmed_tests: Vec<String> = Vec::new();
    for v in view["stages"]["patch_and_verdict"]
        .as_array()
        .into_iter()
        .flatten()
    {
        for t in v["protected_tests_confirmed"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if let Some(name) = t.as_str() {
                confirmed_tests.push(escape_html(name));
            }
        }
    }
    let confirmed_html = if confirmed_tests.is_empty() {
        "—".to_owned()
    } else {
        confirmed_tests.join(", ")
    };
    let attempts_count = view["stages"]["model"]["attempts"]
        .as_array()
        .map_or(0, Vec::len);
    let patches_count = view["stages"]["patch_and_verdict"]
        .as_array()
        .map_or(0, Vec::len);
    let retrieval_items = view["stages"]["retrieval"]["items"]
        .as_array()
        .map_or(0, Vec::len);

    let unread_banner = could_not_read_line(view)
        .map(|line| format!(
            "<div class=\"card mt-12\" style=\"border-color:var(--accent);background:var(--accent-soft)\">{}</div>",
            escape_html(&line)
        ))
        .unwrap_or_default();
    let data_json = safe_json_script(view);
    let body = format!(
        r#"<div class="space-between">
  <div>
    <div class="row"><a href="/" class="muted">← All Runs</a><span class="badge {v_cls}">{v_e}</span><span class="badge neutral">{st_e}</span></div>
    <h1 class="mt-12">{t_e}</h1>
    <p class="subtitle">Run <code>{id_e}</code> · Click any stage in the process pipeline to jump to its conversation turn, or ask the local model / another model about any step.</p>
  </div>
  <div class="row">
    <a class="btn" href="/api/runs/{id_e}" target="_blank">Raw JSON</a>
    <a class="btn" href="/loop">Customize Loop Steps</a>
  </div>
</div>
{unread_banner}
<section class="card">
  <div class="space-between">
    <h2>Process Visualization · Agentic Loop Pipeline</h2>
    <span class="muted" style="font-size:12px">Click a node to inspect its input &amp; output</span>
  </div>
  <div id="pipeline-svg" class="svg-wrap mt-12"></div>
</section>
<section class="grid grid-2 mt-16">
  <div class="card"><h2>Execution Waterfall (Latency Breakdown)</h2><div id="waterfall-svg" class="svg-wrap"></div></div>
  <div class="card"><h2>Tokens &amp; Diff Churn per Attempt</h2><div id="attempt-metrics-svg" class="svg-wrap"></div></div>
</section>
<div class="split-run mt-16">
  <div>
    <div class="space-between">
      <h2>Step-by-Step Agentic Conversation (Input &amp; Output)</h2>
      <div class="chips" id="turn-filters">
        <button class="chip active" data-filter="all">All turns</button>
        <button class="chip" data-filter="input">Inputs</button>
        <button class="chip" data-filter="output">Model Outputs</button>
        <button class="chip" data-filter="verifier">Verifier &amp; Diffs</button>
      </div>
    </div>
    <div id="conversation-thread" class="conv mt-12"></div>
  </div>
  <aside class="card sticky-panel" id="ask-panel">
    <h2>Ask Model About a Step or Run</h2>
    <p class="muted" style="font-size:12px;margin:0 0 12px">Ask your local Ollama model or any OpenAI-compatible model endpoint about why a step behaved this way. Answers are grounded in the step's real input, output, diff, and verifier checks, and saved to this run.</p>
    <div class="grid" style="gap:10px">
      <div><label for="ask-step-select">Target Step / Scope</label><select id="ask-step-select"></select></div>
      <div class="grid" style="grid-template-columns:1fr 1fr;gap:8px">
        <div><label for="ask-provider">Provider</label><select id="ask-provider"><option value="ollama">Local Ollama</option><option value="openai_compat">Other (OpenAI-compat)</option></select></div>
        <div id="ollama-model-field"><label for="ask-model">Local Model</label><select id="ask-model"></select></div>
      </div>
      <div id="custom-model-fields" style="display:none" class="grid">
        <div><label for="ask-model-custom">OpenAI-Compatible Model</label><input id="ask-model-custom" placeholder="e.g. qwen3-vl:2b-instruct or llama3.3"></div>
        <div><label for="ask-endpoint">Endpoint URL (defaults to local Ollama /v1)</label><input id="ask-endpoint" placeholder="http://127.0.0.1:11434/v1/chat/completions"></div>
        <div><label for="ask-key-env">API Key Env Var (optional)</label><input id="ask-key-env" placeholder="OPENAI_API_KEY"></div>
      </div>
      <div>
        <label>Quick Questions</label>
        <div class="chips">
          <button type="button" class="chip quick-q">Why did this step fail or pass?</button>
          <button type="button" class="chip quick-q">Explain this diff concisely</button>
          <button type="button" class="chip quick-q">What custom loop instruction would prevent this issue?</button>
        </div>
      </div>
      <div><label for="ask-question">Your Question</label><textarea id="ask-question" placeholder="Ask about this step's prompt, model output, diff, or verifier findings…" style="min-height:74px"></textarea></div>
      <div class="row"><button id="ask-submit" type="button" class="btn btn-primary" style="flex:1;justify-content:center">Ask Model</button></div>
      <div id="ask-status"></div>
    </div>
    <div id="qa-thread" class="qa-thread"></div>
  </aside>
</div>
<details class="card mt-16">
  <summary><strong>Stage Summary &amp; Checkpoint timeline</strong></summary>
  <div class="grid grid-3 mt-12">
    <div><span class="badge neutral">1</span>Task: {t_e}</div>
    <div><span class="badge neutral">2</span>Retrieval: {retrieval_items} item(s)</div>
    <div><span class="badge neutral">3</span>Model attempts: {attempts_count}</div>
    <div><span class="badge neutral">4</span>Patch: {patches_count} candidate(s)</div>
    <div><span class="badge neutral">5</span>Independent verdict: {v_e} (confirmed: {confirmed_html})</div>
  </div>
  <div class="mt-12" style="overflow-x:auto">
    <table><thead><tr><th>Seq</th><th>Time</th><th>Event</th></tr></thead><tbody>{timeline_rows}</tbody></table>
  </div>
</details>
<script id="run-data" type="application/json">{data_json}</script>"#,
        id_e = escape_html(id),
        t_e = escape_html(title),
        v_e = escape_html(verdict),
        st_e = escape_html(status),
    );

    shell_page(&format!("Molly · Run {id}"), "runs", &body, "run.js")
}

#[must_use]
pub fn graph_html(default_workspace: &str, store_path: &str, initial_overview: &Value) -> String {
    let initial_json = safe_json_script(initial_overview);
    let body = format!(
        r#"<div class="space-between">
  <div>
    <h1>Three-Graph Retrieval &amp; Code Representation</h1>
    <p class="subtitle">Explore Molly's native SQLite knowledge store (<code>{store_e}</code>) across Framework Docs, Application Code Symbols/Dependencies, and Work/TODO Graphs — and compile live evidence packs.</p>
  </div>
</div>
<section class="grid grid-3" id="ns-cards">
  <div class="card"><div class="kpi-label">Framework Docs Graph</div><div class="kpi-value" id="ns-fw-nodes">—</div><div class="kpi-sub" id="ns-fw-edges">edges</div></div>
  <div class="card"><div class="kpi-label">Application Code Graph</div><div class="kpi-value" id="ns-app-nodes" style="color:var(--info)">—</div><div class="kpi-sub" id="ns-app-edges">symbols &amp; dependencies</div></div>
  <div class="card"><div class="kpi-label">Work / TODO Graph</div><div class="kpi-value" id="ns-work-nodes" style="color:var(--accent)">—</div><div class="kpi-sub" id="ns-work-edges">tasks, runs &amp; blockers</div></div>
</section>
<section class="card mt-16">
  <h2>Populate Three-Graph Knowledge Store</h2>
  <div class="grid" style="grid-template-columns:2fr 1fr auto;gap:10px;align-items:end">
    <div><label for="idx-dir">Workspace Directory</label><input id="idx-dir" value="{ws_e}"></div>
    <div><label for="idx-ws">Workspace ID</label><input id="idx-ws" value="molly"></div>
    <button id="idx-btn" class="btn btn-primary" type="button">Index Application Code</button>
  </div>
  <div class="grid mt-12" style="grid-template-columns:1.3fr 1.7fr auto auto;gap:10px;align-items:end">
    <div><label for="idx-fw-pkg">Composer Package (optional, auto from composer.lock)</label><input id="idx-fw-pkg" placeholder="e.g. illuminate/support"></div>
    <div><label for="idx-fw-docs">Framework Docs Directory</label><input id="idx-fw-docs" value="{ws_e}/docs"></div>
    <button id="idx-fw-btn" class="btn" type="button">Index Framework Docs</button>
    <button id="idx-work-btn" class="btn" type="button">Index Work / Runs Graph</button>
  </div>
  <div id="idx-status" class="mt-12"></div>
</section>
<section class="graph-layout mt-16">
  <div class="card">
    <div class="space-between">
      <h2>Interactive Code &amp; Three-Graph Map</h2>
      <div class="row">
        <div class="chips view-toggle" role="group" aria-label="Graph view mode">
          <button class="chip active" id="view-canvas-btn" data-view="canvas" aria-pressed="true" type="button">Canvas View</button>
          <button class="chip" id="view-list-btn" data-view="list" aria-pressed="false" type="button">List &amp; Mobile View</button>
        </div>
        <input id="graph-search" type="search" placeholder="Search symbol, file, or task…" style="width:200px" aria-label="Search graph">
        <span class="canvas-only row"><button class="btn btn-sm" id="zoom-in" type="button">+</button>
        <button class="btn btn-sm" id="zoom-out" type="button">−</button>
        <button class="btn btn-sm" id="zoom-reset" type="button">Reset</button></span>
      </div>
    </div>
    <nav id="graph-breadcrumbs" class="crumbs mt-12" aria-label="Graph navigation"></nav>
    <p id="graph-summary" class="muted" style="font-size:12px;margin:8px 0 0"></p>
    <div class="chips mt-12" id="ns-filters">
      <button class="chip active" data-ns="all">All Namespaces</button>
      <button class="chip" data-ns="framework">Framework</button>
      <button class="chip" data-ns="application">Application Code</button>
      <button class="chip" data-ns="work">Work / TODO</button>
    </div>
    <div id="graph-explorer" data-view="auto" class="mt-12">
      <div id="graph-canvas" class="svg-wrap" style="background:#090d12;border:1px solid var(--border);border-radius:10px;min-height:420px;overflow:auto"></div>
      <div id="graph-list-view" class="list-view" aria-label="Graph list view without canvas"></div>
    </div>
    <div id="nb-controls" class="nb-controls mt-12" aria-label="Bounded neighborhood controls">
      <strong style="font-size:12px">Bounded Neighborhood</strong>
      <div class="row mt-12">
        <label for="nb-depth" style="margin:0">Depth</label>
        <select id="nb-depth" style="width:auto"><option value="1">1 hop</option><option value="2">2 hops</option><option value="3">3 hops</option></select>
        <button id="nb-run" class="btn btn-sm" type="button">Expand Neighborhood of Selected Node</button>
        <span id="nb-status" class="muted" style="font-size:12px"></span>
      </div>
      <div id="nb-types" class="chips mt-12" aria-label="Edge type filter"></div>
    </div>
  </div>
  <aside class="card">
    <h2>Code &amp; Node Inspector</h2>
    <div id="node-inspector"><p class="muted">Click any node in the graph to inspect its symbol type, file path, relationships, and metadata.</p></div>
    <div class="mt-20"><h3>Relationship &amp; Edge Provenance</h3>
      <div id="edge-provenance" class="mt-12" aria-live="polite"><p class="muted" style="font-size:12px">Click any relationship (an edge in the map, a node's incoming or outgoing list, or a path hop) to see its persisted provenance and open its frozen source.</p></div>
    </div>
    <div class="mt-20"><h3>Symbol &amp; Node Breakdown</h3><div id="symbol-breakdown" class="mt-12"></div></div>
  </aside>
</section>
<section class="card mt-16" id="path-finder">
  <h2>Path Finder</h2>
  <p class="muted" style="margin:0 0 12px;font-size:13px">Finds the shortest persisted path between two indexed nodes. It reads stored edges only and says so when none exists.</p>
  <div class="grid path-grid">
    <div><label for="path-from">From (node id or label)</label><input id="path-from" list="path-node-options" autocomplete="off"><div id="path-from-name" class="muted" style="font-size:11px"></div></div>
    <div><label for="path-to">To (node id or label)</label><input id="path-to" list="path-node-options" autocomplete="off"><div id="path-to-name" class="muted" style="font-size:11px"></div></div>
    <div><label for="path-depth">Max hops</label><input id="path-depth" type="number" value="8" min="1" max="16"></div>
    <div><label for="path-directed">Direction</label><select id="path-directed"><option value="false">Either direction</option><option value="true">Follow edge direction</option></select></div>
    <button id="path-run" class="btn btn-primary" type="button">Find Path</button>
  </div>
  <datalist id="path-node-options"></datalist>
  <div id="path-result" class="mt-16" aria-live="polite"></div>
</section>
<section class="card mt-16">
  <h2>Live Three-Graph Evidence Pack Compiler</h2>
  <p class="muted" style="margin:0 0 12px;font-size:13px">Run <code>molly_knowledge::compiler::compile_evidence</code> directly from the UI to see what Molly packs, cites, omits, or blocks for a task or question.</p>
  <div class="grid grid-3">
    <div><label for="pack-concept">Question / Concept / Goal</label><input id="pack-concept" placeholder="e.g. dashboard request parsing and loop steps"></div>
    <div><label for="pack-targets">Explicit Target Files (comma-separated)</label><input id="pack-targets" placeholder="e.g. crates/molly-core/src/dashboard.rs"></div>
    <div class="grid" style="grid-template-columns:1fr 1fr;gap:8px">
      <div><label for="pack-mode">Mode</label><select id="pack-mode"><option value="ask">Ask</option><option value="plan">Plan</option><option value="execute">Execute</option></select></div>
      <div><label for="pack-budget">Token Budget</label><input id="pack-budget" type="number" value="6000" min="512" max="64000"></div>
    </div>
  </div>
  <div class="row mt-12"><button id="pack-run" class="btn btn-primary" type="button">Compile Evidence Pack</button><span id="pack-status" class="muted" style="font-size:12px"></span></div>
  <div id="pack-result" class="mt-16"></div>
</section>
<script id="graph-data" type="application/json">{initial_json}<\/script>"#,
        ws_e = escape_html(default_workspace),
        store_e = escape_html(store_path),
        initial_json = initial_json,
    );

    shell_page(
        "Molly · Three-Graph & Code Explorer",
        "graph",
        &body,
        "graph.js",
    )
}

#[must_use]
pub fn loop_studio_html(initial_steps: &Value) -> String {
    let initial_json = safe_json_script(initial_steps);
    let body = format!(
        r#"<div class="space-between">
  <div>
    <h1>Agentic Loop Customization Studio</h1>
    <p class="subtitle">Add, edit, reorder, and scope custom loop steps with specific instructions per <b>Install</b>, <b>Project</b>, or <b>Subset</b> (path glob or task prefix). Saved to <code>&lt;state&gt;/loop-steps.json</code> and automatically applied by <code>molly-core run</code>.</p>
  </div>
</div>
<section class="card">
  <h2>Loop Hook Architecture (Live Step Counts)</h2>
  <div id="loop-arch-svg" class="svg-wrap mt-12"></div>
</section>
<div class="grid grid-2 mt-16" style="align-items:start">
  <section class="card">
    <h2 id="form-title">Add Custom Loop Step</h2>
    <input type="hidden" id="step-id">
    <div class="grid" style="gap:10px">
      <div><label for="step-name">Step Name</label><input id="step-name" placeholder="e.g. Enforce strict PHP/Rust seam rules"></div>
      <div class="grid" style="grid-template-columns:1fr 1fr;gap:10px">
        <div><label for="step-hook">Loop Hook Point</label><select id="step-hook"><option value="before_implement">Before Implement</option><option value="during_implement">During Implement</option><option value="after_verify">After Verify</option><option value="before_repair">Before Repair</option><option value="custom_stage">Custom Stage</option></select></div>
        <div><label for="step-scope-kind">Scope Level</label><select id="step-scope-kind"><option value="install">Install (all runs)</option><option value="project">Project (repo name/path)</option><option value="subset">Subset (glob or task:prefix)</option></select></div>
      </div>
      <div class="grid" style="grid-template-columns:1fr 1fr;gap:10px">
        <div><label for="step-scope-value">Scope Value</label><input id="step-scope-value" placeholder="e.g. molly or crates/molly-core/**"></div>
        <div><label for="step-model">Model Override (optional)</label><input id="step-model" list="local-models-list" placeholder="Default workflow model"><datalist id="local-models-list"></datalist></div>
      </div>
      <div><label for="step-instructions">Specific Step Instructions</label><textarea id="step-instructions" placeholder="Write the exact instructions Molly should inject at this step…"></textarea></div>
      <div class="row"><button id="step-save" type="button" class="btn btn-primary">Save Step</button><button id="step-reset" type="button" class="btn">Clear Form</button></div>
      <div id="step-status"></div>
    </div>
  </section>
  <section class="card">
    <h2>Live Scope Resolution Previewer</h2>
    <p class="muted" style="margin:0 0 10px;font-size:12px">Test which install, project, and subset steps activate for any target run and inspect the exact prompt block Molly will inject.</p>
    <div class="grid" style="gap:10px">
      <div class="grid" style="grid-template-columns:1fr 1fr;gap:8px">
        <div><label for="prev-project">Project / Repo</label><input id="prev-project" value="molly"></div>
        <div><label for="prev-task">Task ID</label><input id="prev-task" value="MME-9527"></div>
      </div>
      <div class="grid" style="grid-template-columns:2fr 1fr;gap:8px">
        <div><label for="prev-files">Target File(s) (comma-separated)</label><input id="prev-files" value="crates/molly-core/src/dashboard.rs"></div>
        <div><label for="prev-stage">Attempt</label><select id="prev-stage"><option value="false">Implement</option><option value="true">Repair</option></select></div>
      </div>
      <button id="prev-run" type="button" class="btn">Preview Effective Pipeline</button>
      <div id="prev-out"></div>
    </div>
  </section>
</div>
<section class="card mt-16">
  <div class="space-between"><h2>Configured Custom Steps</h2><span id="steps-count" class="muted" style="font-size:12px"></span></div>
  <div id="steps-list" class="mt-12"></div>
</section>
<script id="loop-steps-data" type="application/json">{initial_json}<\/script>"#,
        initial_json = initial_json,
    );

    shell_page("Molly · Agentic Loop Studio", "loop", &body, "loop.js")
}
