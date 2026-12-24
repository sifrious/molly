//! Saved seam revisions for the graph parity tests: the PHP server builds them (`plan` and `write`
//! operations in a git workspace) and SQL or disk edits set each state, as in `parity_seam_runs.rs`.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{Fixture, call, php_lines, repo_root};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

static RUN_IDS: AtomicU64 = AtomicU64::new(1);

pub const SEAM: &str = "laravel-framework/controllers";
pub const STEPS: [&str; 8] = [
    "harness",
    "pre",
    "lock",
    "implementation",
    "post",
    "sensitivity",
    "cleanup",
    "handoff",
];

pub fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=Molly Tests",
            "-c",
            "user.email=tests@example.com",
            "-c",
            "commit.gpgsign=false",
            "-C",
        ])
        .arg(dir)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A git workspace shaped as the bundled `laravel-framework/controllers` pack expects.
pub fn make_workspace(fixture: &Fixture, name: &str) -> PathBuf {
    let ws = fixture.root.join(name);
    for dir in ["app", "routes", "tests/Feature", "tests/Unit"] {
        std::fs::create_dir_all(ws.join(dir)).unwrap();
    }
    std::fs::write(ws.join("routes/web.php"), "<?php").unwrap();
    std::fs::write(ws.join(".gitignore"), "/.molly/\n/storage/\n").unwrap();
    std::fs::write(
        ws.join("composer.lock"),
        r#"{"packages":[{"name":"laravel/framework","version":"v13.0.0"}]}"#,
    )
    .unwrap();
    std::fs::write(ws.join("artisan"), "<?php // fixture").unwrap();
    // A task is created only in a Laravel application: an artisan file and a composer.json
    // that requires laravel/framework.
    std::fs::write(
        ws.join("composer.json"),
        r#"{"name":"example/app","require":{"laravel/framework":"^13.0"}}"#,
    )
    .unwrap();
    git(&ws, &["init", "--quiet"]);
    git(&ws, &["add", "-A"]);
    git(&ws, &["commit", "--quiet", "--allow-empty", "-m", "Start"]);
    ws.canonicalize().unwrap()
}

pub fn guide_version() -> String {
    let guide: Value = serde_json::from_str(
        &std::fs::read_to_string(repo_root().join("resources/planning/guide.json")).unwrap(),
    )
    .unwrap();
    guide["version"].as_str().unwrap().to_owned()
}

pub fn contract() -> Value {
    let file: Value = serde_json::from_str(
        &std::fs::read_to_string(
            repo_root()
                .join("resources/seams/packs/laravel-framework/controllers/conformance.json"),
        )
        .unwrap(),
    )
    .unwrap();
    file["contract"].clone()
}

pub fn db(fixture: &Fixture) -> Connection {
    Connection::open(&fixture.db).unwrap()
}

pub fn structured(line: &str) -> Value {
    let response: Value = serde_json::from_str(line).unwrap();
    response["result"]["structuredContent"].clone()
}

/// One saved revision with its own workspace and plan.
pub struct Scenario {
    pub name: String,
    pub workspace: PathBuf,
    pub plan: String,
    pub id: String,
    pub digest: String,
    pub task: Option<String>,
    pub runs: u32,
}

/// Saves one revision per name through the PHP `plan` operation.
pub fn plan_scenarios(fixture: &Fixture, names: &[&str]) -> Vec<Scenario> {
    let connection = db(fixture);
    let mut prepared = Vec::new();
    let mut requests = Vec::new();
    for (index, name) in names.iter().enumerate() {
        let workspace = make_workspace(fixture, name);
        let plan = format!("5a5a5a5a-aaaa-4bbb-8ccc-{:012}", index + 1);
        connection
            .execute(
                "insert into molly_plans (id, description, review_mode, answers, guide_version, created_at, updated_at) \
                 values (?1, 'Verify readiness.', 'skip', '[]', ?2, '2026-12-01 10:00:00', '2026-12-01 10:00:00')",
                params![plan, guide_version()],
            )
            .unwrap();
        requests.push(call(
            index as i64 + 1,
            "molly_seam",
            json!({"operation": "plan", "workspace": workspace, "seam": SEAM, "plan": plan, "contract": contract()}),
        ));
        prepared.push((name.to_string(), workspace, plan));
    }
    let lines = php_lines(fixture, &requests);
    prepared
        .into_iter()
        .zip(lines)
        .map(|((name, workspace, plan), line)| {
            let revision = structured(&line);
            let id = revision["revision_id"]
                .as_str()
                .unwrap_or_else(|| panic!("plan {name}: {line}"))
                .to_owned();
            let digest = revision["revision_digest"].as_str().unwrap().to_owned();
            Scenario {
                name,
                workspace,
                plan,
                id,
                digest,
                task: None,
                runs: 0,
            }
        })
        .collect()
}

/// The PHP `write` operation: writes the generated test and creates the task.
pub fn write_tests(fixture: &Fixture, scenarios: &mut [Scenario]) {
    let requests: Vec<Value> = scenarios
        .iter()
        .enumerate()
        .map(|(index, scenario)| {
            call(
                index as i64 + 1,
                "molly_seam",
                json!({"operation": "write", "revision": scenario.id, "digest": scenario.digest}),
            )
        })
        .collect();
    for (scenario, line) in scenarios.iter_mut().zip(php_lines(fixture, &requests)) {
        let written = structured(&line);
        let task = written["task_id"]
            .as_str()
            .unwrap_or_else(|| panic!("write {}: {line}", scenario.name))
            .to_owned();
        scenario.task = Some(task);
    }
}

pub fn status_of(fixture: &Fixture, scenario: &Scenario) -> Value {
    let lines = php_lines(
        fixture,
        &[call(
            1,
            "molly_seam_read",
            json!({"operation": "status", "revision": scenario.id}),
        )],
    );
    structured(&lines[0])
}

/// A saved attempt of one step. A passing attempt gets one evidence file under `.molly/`.
pub struct Attempt<'a> {
    pub step: &'a str,
    pub status: &'a str,
    pub state: Option<&'a str>,
    /// Evidence file contents; the artifact lists its real digest.
    pub artifact: Option<&'a str>,
    pub observed: Value,
}

impl<'a> Attempt<'a> {
    pub fn pass(step: &'a str) -> Self {
        Self {
            step,
            status: "completed",
            state: Some("PASS"),
            artifact: Some("evidence"),
            observed: json!({}),
        }
    }
}

pub fn add_attempt(fixture: &Fixture, scenario: &mut Scenario, attempt: Attempt) -> String {
    scenario.runs += 1;
    let id = format!(
        "7a7a7a7a-bbbb-4ccc-8ddd-{:012}",
        RUN_IDS.fetch_add(1, Ordering::Relaxed)
    );
    let artifacts = match attempt.artifact {
        Some(contents) => {
            let path = scenario
                .workspace
                .join(format!(".molly/seam/{id}/result.json"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, contents).unwrap();
            vec![json!({"path": path.to_string_lossy(), "sha256": sha(contents.as_bytes())})]
        }
        None => vec![],
    };
    let mut report = json!({"seam": {"step_id": attempt.step, "artifacts": artifacts}});
    if let Some(state) = attempt.state {
        report["step_result"] = json!({"state": state, "observed": attempt.observed, "error": null, "duration_ms": 12.5});
    }
    insert_run(fixture, scenario, &id, attempt.status, &report);
    id
}

pub fn insert_run(fixture: &Fixture, scenario: &Scenario, id: &str, status: &str, report: &Value) {
    db(fixture)
        .execute(
            "insert into molly_runs (id, task_id, prompt, workspace, status, report, created_at, updated_at) \
             values (?1, ?2, 'p', ?3, ?4, ?5, ?6, ?6)",
            params![
                id,
                scenario.task,
                scenario.workspace.to_string_lossy(),
                status,
                serde_json::to_string(report).unwrap(),
                format!("2026-12-02 10:00:{:02}", scenario.runs)
            ],
        )
        .unwrap();
}

pub fn all_passed(fixture: &Fixture, scenario: &mut Scenario, through: &str) {
    for step in STEPS {
        let mut attempt = Attempt::pass(step);
        if step == "post" {
            let candidate = status_of(fixture, scenario)["baseline"]["tree_digest"].clone();
            attempt.observed = json!({"candidate": {"tree_digest": candidate}, "verification": {"command": ["php", "-v"], "exit_code": 0}});
        }
        add_attempt(fixture, scenario, attempt);
        if step == through {
            break;
        }
    }
}

/// Rewrites the saved snapshot and keeps `digest` equal to its canonical hash, as `plan` would have.
pub fn retarget(fixture: &Fixture, id: &str, change: impl FnOnce(&mut Value)) {
    let connection = db(fixture);
    let text: String = connection
        .query_row(
            "select snapshot from molly_seam_revisions where id = ?1",
            [id],
            |row| row.get(0),
        )
        .unwrap();
    let mut snapshot: Value = serde_json::from_str(&text).unwrap();
    change(&mut snapshot);
    let saved = serde_json::to_string(&snapshot).unwrap();
    let php = molly_phpjson::decode(&saved, 512).unwrap();
    let digest = sha(molly_seams::canonical_json(&php).unwrap().as_bytes());
    connection
        .execute(
            "update molly_seam_revisions set snapshot = ?1, digest = ?2 where id = ?3",
            params![saved, digest, id],
        )
        .unwrap();
}

static REPORT_RUNS: AtomicU64 = AtomicU64::new(1);

/// Inserts one run of the scenario's task with a chosen report. Runs sort after each other by their time.
pub fn add_report(
    fixture: &Fixture,
    scenario: &mut Scenario,
    status: &str,
    report: &Value,
) -> String {
    scenario.runs += 1;
    let number = REPORT_RUNS.fetch_add(1, Ordering::Relaxed);
    let id = format!("7a7a7a7a-dddd-4eee-8fff-{number:012}");
    let seconds = scenario.runs;
    db(fixture)
        .execute(
            "insert into molly_runs (id, task_id, prompt, workspace, status, report, created_at, updated_at) \
             values (?1, ?2, 'p', ?3, ?4, ?5, ?6, ?6)",
            params![
                id,
                scenario.task,
                scenario.workspace.to_string_lossy(),
                status,
                serde_json::to_string(report).unwrap(),
                format!(
                    "2026-12-04 {:02}:{:02}:{:02}",
                    seconds / 3600,
                    (seconds / 60) % 60,
                    seconds % 60
                )
            ],
        )
        .unwrap();
    id
}

/// One review finding as a model reports it.
pub fn finding(code: Value, path: Value, line: Value) -> Value {
    json!({"code": code, "path": path, "line": line, "problem": "Stored data can be derived.",
        "classification": "accidental", "severity": "high", "recommendation": "Compute it on read."})
}
