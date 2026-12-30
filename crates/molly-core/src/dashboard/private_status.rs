//! Read-only local view of operator-published safe stage observations.
use std::{collections::BTreeSet, fmt::Write as _, io::Read, path::Path};

use serde::{Deserialize, Serialize};

use super::{Answer, HTML, JSON, json_err, not_found, ok_answer, ui};

#[derive(Copy, Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum State {
    Ready,
    Blocked,
    Prepared,
    Verifying,
    Running,
}
impl State {
    const fn label(self) -> &'static str {
        match self {
            Self::Ready => "Ready for",
            Self::Blocked => "Blocked at",
            Self::Prepared => "Prepared for",
            Self::Verifying => "Verifying",
            Self::Running => "Running",
        }
    }
}

#[derive(Copy, Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum ScopeLimit {
    DocsSliceOnly,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Row {
    ticket: String,
    repo: String,
    completed_stage: u8,
    state: State,
    tests: Option<u32>,
    assertions: Option<u32>,
    evidence_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scope_limit: Option<ScopeLimit>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: String,
    rows: Vec<Row>,
}

fn slug(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        && !matches!(value, "." | "..")
}

fn valid(row: &Row) -> bool {
    let ticket = row.ticket.split_once('-').is_some_and(|(name, number)| {
        !name.is_empty()
            && name.bytes().all(|b| b.is_ascii_uppercase())
            && !number.is_empty()
            && number.bytes().all(|b| b.is_ascii_digit())
            && row.ticket.len() <= 24
    });
    ticket
        && row
            .repo
            .split_once('/')
            .is_some_and(|(owner, repo)| slug(owner) && slug(repo))
        && row.completed_stage < 12
        && row.tests.is_some() == row.assertions.is_some()
        && row.evidence_at.as_ref().is_none_or(|time| {
            time.len() <= 32
                && time.contains('T')
                && time.ends_with('Z')
                && time
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b"-:TZ.".contains(&b))
        })
}

fn read(path: &Path) -> Option<Manifest> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(65_537)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 65_536 {
        return None;
    }
    let manifest: Manifest = serde_json::from_slice(&bytes).ok()?;
    let unique = manifest
        .rows
        .iter()
        .map(|r| &r.ticket)
        .collect::<BTreeSet<_>>();
    (manifest.schema == "molly.private_status.v1"
        && manifest.rows.len() <= 100
        && unique.len() == manifest.rows.len()
        && manifest.rows.iter().all(valid))
    .then_some(manifest)
}

pub(super) fn answer(method: &str, path: &str, source: &Path) -> Answer {
    if !matches!(method, "GET" | "HEAD") {
        return not_found("not found\n");
    }
    if path == "/assets/app.css" {
        let (ty, body) = ui::asset("app.css").expect("shared dashboard style");
        return ok_answer(ty, body.to_owned());
    }
    if !matches!(path, "/" | "/private-status" | "/api/private-status") {
        return not_found("not found\n");
    }
    let Some(manifest) = read(source) else {
        return json_err(
            "503 Service Unavailable",
            "Private stage status is unavailable.",
        );
    };
    let document = serde_json::to_string(&manifest).expect("status serialization");
    if path == "/api/private-status" {
        return ok_answer(JSON, document);
    }
    ok_answer(
        HTML,
        page(&manifest, &molly_verify::sha256_hex(document.as_bytes())),
    )
}

fn cards(manifest: &Manifest) -> String {
    let mut body = String::new();
    for row in &manifest.rows {
        let ticket = ui::escape_html(&row.ticket);
        let repo = ui::escape_html(&row.repo);
        let observation = row
            .evidence_at
            .as_deref()
            .map(ui::escape_html)
            .unwrap_or_default();
        let checks = match (row.tests, row.assertions) {
            (Some(t), Some(a)) => format!("<p>{t} tests · {a} assertions in recorded evidence</p>"),
            _ => String::new(),
        };
        let scope = match row.scope_limit {
            Some(ScopeLimit::DocsSliceOnly) => {
                "<p>Docs slice only; full ticket closure not verified.</p>"
            }
            None => "",
        };
        let _ = write!(
            body,
            "<article class=\"status-card\"><h2>{ticket}</h2><p>{repo}</p><p><strong>{} Step {}</strong></p><p>Steps completed: {} / 12</p>{checks}{scope}<small>{observation}</small></article>",
            row.state.label(),
            row.completed_stage + 1,
            row.completed_stage
        );
    }
    body
}

fn page(manifest: &Manifest, digest: &str) -> String {
    let cards = cards(manifest);
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1"><meta name="status-digest" content="{digest}">
<title>Molly · Private work status</title><link rel="stylesheet" href="/assets/app.css">
<style>main{{width:min(920px,calc(100% - 32px));margin:3rem auto}}.stage-grid{{display:grid;grid-template-columns:repeat(auto-fit,minmax(250px,1fr));gap:1rem}}.status-card{{padding:1rem;border:1px solid var(--border,#c0cad2);border-radius:.65rem}}.status-card h2{{font-size:1.1rem}}.status-card p{{margin:.4rem 0}}small{{opacity:.8}}</style></head>
<body><main><header><h1>Molly work status</h1><p>Private Studio view. Source updates reflect recorded evidence, not an estimate of progress.</p></header>
<section class="stage-grid" aria-label="Ticket stages">{cards}</section><p><small>Read-only on this Mac. Tickets are not marked done here.</small></p></main>
<script>const observed=document.querySelector('meta[name="status-digest"]').content;
let checking=false; async function refresh(){{if(document.hidden||checking||!window.crypto?.subtle)return;checking=true;try{{const r=await fetch('/api/private-status',{{cache:'no-store'}});if(!r.ok)return;const digest=await crypto.subtle.digest('SHA-256',await r.arrayBuffer());const actual=Array.from(new Uint8Array(digest),x=>x.toString(16).padStart(2,'0')).join('');if(actual!==observed)location.reload();}}catch{{}}finally{{checking=false;}}}}
setInterval(refresh,15000);document.addEventListener('visibilitychange',refresh);</script></body></html>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_status_projects_verified_rows_and_refuses_other_surfaces() {
        let dir = molly_verify::scratch_dir("private-status");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("private.json");
        let manifest = r#"{ "schema":"molly.private_status.v1","rows":[{"ticket":"MME-11","repo":"owner/repo","completed_stage":4,"state":"prepared","scope_limit":"docs_slice_only"}]}"#;
        std::fs::write(&path, manifest).unwrap();
        let view = answer("GET", "/private-status", &path);
        assert!(view.body.contains("Prepared for Step 5"));
        assert!(view.body.contains("full ticket closure not verified"));
        assert!(!view.body.contains("private.json"));
        assert!(!answer("GET", "/api/runs", &path).status.starts_with("200"));
        assert!(
            !answer("POST", "/api/private-status", &path)
                .status
                .starts_with("200")
        );
        std::fs::write(
            &path,
            manifest.replace("\"completed_stage\":4", "\"completed_stage\":255"),
        )
        .unwrap();
        assert!(
            answer("GET", "/api/private-status", &path)
                .status
                .starts_with("503")
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
