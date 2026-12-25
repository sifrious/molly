//! `preview`, `status`, `report`, `molly://seam-runs/{revision}` and `seam-instructions-prompt`
//! against the PHP server, for saved seam revisions in many states.
//!
//! PHP builds the revisions: the `plan` operation saves one in a git workspace and `write` writes
//! its generated test and creates its task. These helpers use the PHP server only to build
//! fixtures, because the Rust server serves no mutating operation. The rest of each state is set
//! with SQL (attempts, cancel request, a newer revision, planning decisions) or on disk (changed
//! files, evidence artifacts). Every response line must be byte-identical.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use common::{Fixture, assert_parity, call, php_lines, repo_root, request, rust_lines};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

static RUN_IDS: AtomicU64 = AtomicU64::new(1);

const SEAM: &str = "laravel-framework/controllers";
const STEPS: [&str; 8] = [
    "harness",
    "pre",
    "lock",
    "implementation",
    "post",
    "sensitivity",
    "cleanup",
    "handoff",
];

fn fixture() -> Option<Fixture> {
    match Fixture::build() {
        Ok(fixture) => Some(fixture),
        Err(reason) => {
            eprintln!("SKIPPED parity_seam_runs: the PHP oracle is unavailable: {reason}");
            None
        }
    }
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn git(dir: &Path, args: &[&str]) {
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
fn make_workspace(fixture: &Fixture, name: &str) -> PathBuf {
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

fn guide_version() -> String {
    let guide: Value = serde_json::from_str(
        &std::fs::read_to_string(repo_root().join("resources/planning/guide.json")).unwrap(),
    )
    .unwrap();
    guide["version"].as_str().unwrap().to_owned()
}

fn contract() -> Value {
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

fn db(fixture: &Fixture) -> Connection {
    Connection::open(&fixture.db).unwrap()
}

fn structured(line: &str) -> Value {
    let response: Value = serde_json::from_str(line).unwrap();
    response["result"]["structuredContent"].clone()
}

/// One saved revision with its own workspace and plan.
struct Scenario {
    name: String,
    workspace: PathBuf,
    plan: String,
    id: String,
    digest: String,
    task: Option<String>,
    runs: u32,
}

/// Saves one revision per name through the PHP `plan` operation.
fn plan_scenarios(fixture: &Fixture, names: &[&str]) -> Vec<Scenario> {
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
fn write_tests(fixture: &Fixture, scenarios: &mut [Scenario]) {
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

fn status_of(fixture: &Fixture, scenario: &Scenario) -> Value {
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
struct Attempt<'a> {
    step: &'a str,
    status: &'a str,
    state: Option<&'a str>,
    /// Evidence file contents; the artifact lists its real digest.
    artifact: Option<&'a str>,
    observed: Value,
}

impl<'a> Attempt<'a> {
    fn pass(step: &'a str) -> Self {
        Self {
            step,
            status: "completed",
            state: Some("PASS"),
            artifact: Some("evidence"),
            observed: json!({}),
        }
    }
}

fn add_attempt(fixture: &Fixture, scenario: &mut Scenario, attempt: Attempt) -> String {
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

fn insert_run(fixture: &Fixture, scenario: &Scenario, id: &str, status: &str, report: &Value) {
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

/// Every operation that shows one revision.
fn views(id: &str, offset: i64) -> Vec<Value> {
    vec![
        call(
            offset + 1,
            "molly_seam_read",
            json!({"operation": "preview", "revision": id}),
        ),
        call(
            offset + 2,
            "molly_seam_read",
            json!({"operation": "status", "revision": id}),
        ),
        call(
            offset + 3,
            "molly_seam_read",
            json!({"operation": "report", "revision": id}),
        ),
        call(
            offset + 4,
            "molly_seam",
            json!({"operation": "status", "revision": id}),
        ),
        request(
            offset + 5,
            "resources/read",
            json!({"uri": format!("molly://seam-runs/{id}")}),
        ),
        request(
            offset + 6,
            "prompts/get",
            json!({"name": "seam-instructions-prompt", "arguments": {"revision": id}}),
        ),
    ]
}

/// Asserts parity for a scenario and returns its status response as Rust printed it.
fn parity(fixture: &Fixture, scenario: &Scenario) -> Value {
    let lines = assert_parity(fixture, &scenario.name, &views(&scenario.id, 0));
    structured(&lines[1])
}

fn all_passed(fixture: &Fixture, scenario: &mut Scenario, through: &str) {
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

#[test]
fn revisions_before_and_after_the_tests_are_written_match_php() {
    let Some(fixture) = fixture() else { return };
    let mut scenarios = plan_scenarios(
        &fixture,
        &["fresh", "written", "ready", "blocked", "active"],
    );
    let (fresh, mut rest) = scenarios.split_first_mut().unwrap();
    write_tests(&fixture, rest);
    assert_eq!(parity(&fixture, fresh)["status"], "preview");
    let [written, ready, blocked, active] = &mut rest else {
        panic!("four scenarios")
    };
    assert_eq!(parity(&fixture, written)["status"], "ready");
    all_passed(&fixture, ready, "pre");
    let state = parity(&fixture, ready);
    assert_eq!(
        (state["status"].as_str(), state["guard_error"].clone()),
        (Some("ready"), Value::Null)
    );
    add_attempt(&fixture, blocked, Attempt::pass("harness"));
    add_attempt(
        &fixture,
        blocked,
        Attempt {
            step: "pre",
            status: "failed",
            state: Some("FAIL"),
            artifact: Some("fail"),
            observed: json!({"classification": {"classification": "missing_behavior"}}),
        },
    );
    assert_eq!(parity(&fixture, blocked)["status"], "blocked");
    add_attempt(&fixture, active, Attempt::pass("harness"));
    add_attempt(
        &fixture,
        active,
        Attempt {
            step: "pre",
            status: "running",
            state: None,
            artifact: None,
            observed: json!({}),
        },
    );
    let state = parity(&fixture, active);
    assert_eq!(
        state["allowed_actions"],
        json!(["status", "cancel", "resume"])
    );
}

#[test]
fn completed_revisions_with_a_handoff_match_php() {
    let Some(fixture) = fixture() else { return };
    let mut scenarios = plan_scenarios(&fixture, &["done", "acknowledged", "cleanup"]);
    write_tests(&fixture, &mut scenarios);
    let [done, acknowledged, cleanup] = &mut scenarios[..] else {
        panic!("three scenarios")
    };
    all_passed(&fixture, done, "handoff");
    let state = parity(&fixture, done);
    assert_eq!(state["status"], "completed");
    assert!(state["handoff"].is_object(), "{state}");
    // The acknowledgement an agent saved, read by the handoff attempt.
    for step in &STEPS[..7] {
        add_attempt(&fixture, acknowledged, Attempt::pass(step));
    }
    let candidate = status_of(&fixture, acknowledged)["candidate"]["tree_digest"].clone();
    let mut handoff = Attempt::pass("handoff");
    handoff.observed =
        json!({"acknowledgement": {"recipient": "agent", "candidate_digest": candidate}});
    add_attempt(&fixture, acknowledged, handoff);
    db(&fixture)
        .execute(
            "update molly_seam_revisions set handoff_acknowledgement = ?1 where id = ?2",
            params![json!({"recipient": "agent", "candidate_digest": candidate, "at": "2026-12-03T10:00:00+00:00"}).to_string(), acknowledged.id],
        )
        .unwrap();
    assert_eq!(parity(&fixture, acknowledged)["status"], "completed");
    // Cleanup passed and the handoff step has not run: the handoff identity is shown.
    all_passed(&fixture, cleanup, "cleanup");
    let state = parity(&fixture, cleanup);
    assert_eq!(
        state["allowed_actions"],
        json!(["acknowledge", "advance", "cancel"])
    );
    assert!(state["handoff"].is_object());
}

#[test]
fn cancelled_and_superseded_revisions_match_php() {
    let Some(fixture) = fixture() else { return };
    let mut scenarios = plan_scenarios(
        &fixture,
        &["cancelled", "cancelling", "superseded", "cancelled_preview"],
    );
    write_tests(&fixture, &mut scenarios[..3]);
    let [cancelled, cancelling, superseded, preview] = &mut scenarios[..] else {
        panic!("four scenarios")
    };
    add_attempt(&fixture, cancelled, Attempt::pass("harness"));
    add_attempt(&fixture, cancelling, Attempt::pass("harness"));
    add_attempt(
        &fixture,
        cancelling,
        Attempt {
            step: "pre",
            status: "queued",
            state: None,
            artifact: None,
            observed: json!({}),
        },
    );
    let connection = db(&fixture);
    for id in [&cancelled.id, &cancelling.id, &preview.id] {
        connection
            .execute("update molly_seam_revisions set cancel_requested_at = '2026-12-03 09:00:00' where id = ?1", [id])
            .unwrap();
    }
    assert_eq!(parity(&fixture, cancelled)["status"], "cancelled");
    assert_eq!(parity(&fixture, cancelling)["status"], "cancelling");
    assert_eq!(parity(&fixture, preview)["status"], "cancelled");
    add_attempt(&fixture, superseded, Attempt::pass("harness"));
    connection
        .execute(
            "insert into molly_seam_revisions (id, plan_id, seam_id, number, digest, snapshot, created_at, updated_at) \
             select '01a2a5e1-0000-7000-8000-000000000001', plan_id, seam_id, number + 1, ?2, snapshot, created_at, updated_at \
             from molly_seam_revisions where id = ?1",
            params![superseded.id, sha(b"newer")],
        )
        .unwrap();
    assert_eq!(parity(&fixture, superseded)["status"], "superseded");
}

#[test]
fn workspace_drift_matches_php() {
    let Some(fixture) = fixture() else { return };
    let mut scenarios = plan_scenarios(
        &fixture,
        &[
            "scope_file",
            "scope_new",
            "scope_allowed",
            "test_changed",
            "test_missing",
            "env_file",
            "workspace_gone",
        ],
    );
    write_tests(&fixture, &mut scenarios);
    let [
        scope_file,
        scope_new,
        scope_allowed,
        test_changed,
        test_missing,
        env_file,
        gone,
    ] = &mut scenarios[..]
    else {
        panic!("seven scenarios")
    };
    for scenario in [
        &*scope_file,
        &*scope_new,
        &*scope_allowed,
        &*test_changed,
        &*test_missing,
        &*env_file,
        &*gone,
    ] {
        assert_eq!(
            status_of(&fixture, scenario)["guard_error"],
            Value::Null,
            "{} starts clean",
            scenario.name
        );
    }
    std::fs::write(scope_file.workspace.join("artisan"), "<?php // changed").unwrap();
    std::fs::write(scope_new.workspace.join("app/Extra.php"), "<?php").unwrap();
    std::fs::write(
        scope_allowed.workspace.join("routes/web.php"),
        "<?php // allowed production change",
    )
    .unwrap();
    let test_path = "tests/Feature/ReadinessTest.php";
    std::fs::write(test_changed.workspace.join(test_path), "<?php // edited").unwrap();
    std::fs::remove_file(test_missing.workspace.join(test_path)).unwrap();
    std::fs::write(env_file.workspace.join(".env"), "APP_NAME=drift\n").unwrap();
    let state = parity(&fixture, scope_file);
    assert_eq!(state["guard_error"], "CAPABILITY_DENIED");
    assert_eq!(
        parity(&fixture, scope_new)["guard_error"],
        "CAPABILITY_DENIED"
    );
    assert_eq!(parity(&fixture, scope_allowed)["guard_error"], Value::Null);
    assert_eq!(
        parity(&fixture, test_changed)["guard_error"],
        "TEST_DIGEST_CHANGED"
    );
    assert_eq!(
        parity(&fixture, test_missing)["guard_error"],
        "TEST_DIGEST_CHANGED"
    );
    assert_eq!(
        parity(&fixture, env_file)["guard_error"],
        "CAPABILITY_DENIED"
    );
    let moved = gone.workspace.with_file_name("workspace_moved_away");
    std::fs::rename(&gone.workspace, &moved).unwrap();
    parity(&fixture, gone);
}

#[test]
fn evidence_problems_match_php() {
    let Some(fixture) = fixture() else { return };
    let names = [
        "stale_post",
        "no_artifacts",
        "outside",
        "changed_file",
        "missing_file",
        "linked_dir",
        "dot_dot",
        "odd_artifacts",
        "redacted",
    ];
    let mut scenarios = plan_scenarios(&fixture, &names);
    write_tests(&fixture, &mut scenarios);
    let [
        stale_post,
        no_artifacts,
        outside,
        changed_file,
        missing_file,
        linked_dir,
        dot_dot,
        odd_artifacts,
        redacted,
    ] = &mut scenarios[..]
    else {
        panic!("nine scenarios")
    };
    let mut post = Attempt::pass("post");
    post.observed = json!({"candidate": {"tree_digest": "0".repeat(64)}});
    add_attempt(&fixture, stale_post, post);
    add_attempt(
        &fixture,
        no_artifacts,
        Attempt {
            artifact: None,
            ..Attempt::pass("harness")
        },
    );
    // An artifact path outside .molly, then one that lists the wrong digest.
    let run = add_attempt(&fixture, outside, Attempt::pass("harness"));
    let outside_report = json!({"seam": {"step_id": "harness", "artifacts": [{"path": "/etc/hosts", "sha256": "x"}]},
        "step_result": {"state": "PASS", "observed": {}, "error": null}});
    db(&fixture)
        .execute(
            "update molly_runs set report = ?1 where id = ?2",
            params![outside_report.to_string(), run],
        )
        .unwrap();
    let run = add_attempt(&fixture, changed_file, Attempt::pass("harness"));
    let file = changed_file
        .workspace
        .join(format!(".molly/seam/{run}/result.json"));
    std::fs::write(file, "changed after it was recorded").unwrap();
    let run = add_attempt(&fixture, missing_file, Attempt::pass("harness"));
    std::fs::remove_file(
        missing_file
            .workspace
            .join(format!(".molly/seam/{run}/result.json")),
    )
    .unwrap();
    // A linked directory below .molly.
    let run = add_attempt(&fixture, linked_dir, Attempt::pass("harness"));
    let real = linked_dir.workspace.join(format!(".molly/seam/{run}"));
    let link = linked_dir.workspace.join(".molly/linked");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let report = json!({"seam": {"step_id": "harness", "artifacts": [{"path": format!("{}/result.json", link.display()), "sha256": sha(b"evidence")}]},
        "step_result": {"state": "PASS", "observed": {}, "error": null}});
    db(&fixture)
        .execute(
            "update molly_runs set report = ?1 where id = ?2",
            params![report.to_string(), run],
        )
        .unwrap();
    let run = add_attempt(&fixture, dot_dot, Attempt::pass("harness"));
    let report = json!({"seam": {"step_id": "harness", "artifacts": [{"path": format!("{}/.molly/../composer.lock", dot_dot.workspace.display()), "sha256": sha(b"x")}]},
        "step_result": {"state": "PASS", "observed": {}, "error": null}});
    db(&fixture)
        .execute(
            "update molly_runs set report = ?1 where id = ?2",
            params![report.to_string(), run],
        )
        .unwrap();
    let odd_steps = ["harness", "pre", "lock", "implementation"];
    for (index, artifacts) in [
        json!("text"),
        json!([5]),
        json!([{"sha256": "x"}]),
        json!(null),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("7a7a7a7a-bbbb-4ccc-8ddd-{:012}", 900 + index);
        let report = json!({"seam": {"step_id": odd_steps[index], "artifacts": artifacts},
            "step_result": {"state": "PASS", "observed": {}, "error": null}});
        odd_artifacts.runs = 10 + index as u32;
        insert_run(&fixture, odd_artifacts, &id, "completed", &report);
    }
    // A report with a token-shaped secret, a float, empty objects and a run that is not a seam attempt.
    let run = add_attempt(&fixture, redacted, Attempt::pass("harness"));
    let report = json!({"seam": {"step_id": "harness", "artifacts": []},
        "step_result": {"state": "FAIL", "observed": {"note": "token ghp_abcdefghijklmnopqrstuvwxyz0123456789 leaked", "empty": {}, "list": [], "ratio": 0.5, "big": 12345678901_i64},
        "error": {"code": "X", "message": "uni \u{e9}\u{4e2d} / slash"}, "duration_ms": 1234.5678}});
    db(&fixture)
        .execute(
            "update molly_runs set report = ?1 where id = ?2",
            params![report.to_string(), run],
        )
        .unwrap();
    redacted.runs += 1;
    insert_run(
        &fixture,
        redacted,
        "7a7a7a7a-bbbb-4ccc-8ddd-0000000009ff",
        "completed",
        &json!({"note": "not a seam run", "empty": {}}),
    );
    for (scenario, code) in [
        (&*stale_post, "STALE_EVIDENCE"),
        (&*no_artifacts, "ARTIFACT_MISSING"),
        (&*outside, "ARTIFACT_MISSING"),
        (&*changed_file, "ARTIFACT_DIGEST_MISMATCH"),
        (&*missing_file, "ARTIFACT_DIGEST_MISMATCH"),
        (&*linked_dir, "ENVIRONMENT_UNAVAILABLE"),
        (&*dot_dot, "ENVIRONMENT_UNAVAILABLE"),
    ] {
        assert_eq!(
            parity(&fixture, scenario)["guard_error"],
            code,
            "{}",
            scenario.name
        );
    }
    parity(&fixture, odd_artifacts);
    parity(&fixture, redacted);
}

/// Rewrites the saved snapshot and keeps `digest` equal to its canonical hash, as `plan` would have.
fn retarget(fixture: &Fixture, id: &str, change: impl FnOnce(&mut Value)) {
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

#[test]
fn changed_snapshots_and_plans_match_php() {
    let Some(fixture) = fixture() else { return };
    let names = [
        "digest_column",
        "snapshot_edit",
        "pack_changed",
        "planning_changed",
        "plan_deleted",
        "environment",
        "baseline_files",
        "contract_scope",
        "unicode_contract",
    ];
    let mut scenarios = plan_scenarios(&fixture, &names);
    write_tests(&fixture, &mut scenarios);
    let [
        digest_column,
        snapshot_edit,
        pack_changed,
        planning,
        plan_deleted,
        environment,
        baseline_files,
        contract_scope,
        unicode,
    ] = &mut scenarios[..]
    else {
        panic!("nine scenarios")
    };
    let connection = db(&fixture);
    connection
        .execute(
            "update molly_seam_revisions set digest = ?1 where id = ?2",
            params![sha(b"other"), digest_column.id],
        )
        .unwrap();
    // Edited without refreshing the digest.
    let text: String = connection
        .query_row(
            "select snapshot from molly_seam_revisions where id = ?1",
            [&snapshot_edit.id],
            |row| row.get(0),
        )
        .unwrap();
    let edited = text.replacen("Readiness", "Readiness!", 1);
    connection
        .execute(
            "update molly_seam_revisions set snapshot = ?1 where id = ?2",
            params![edited, snapshot_edit.id],
        )
        .unwrap();
    retarget(&fixture, &pack_changed.id, |snapshot| {
        snapshot["pack"]["digest"] = json!("f".repeat(64))
    });
    connection
        .execute(
            "update molly_plans set guide_version = 'old' where id = ?1",
            [&planning.plan],
        )
        .unwrap();
    connection
        .execute(
            "delete from molly_plans where id = ?1",
            [&plan_deleted.plan],
        )
        .unwrap();
    retarget(&fixture, &environment.id, |snapshot| {
        snapshot["baseline"]["environment_digest"] = json!("e".repeat(64))
    });
    retarget(&fixture, &baseline_files.id, |snapshot| {
        snapshot["baseline"]["files"]["composer.lock"] = json!("a".repeat(64))
    });
    retarget(&fixture, &contract_scope.id, |snapshot| {
        snapshot["preview"]["contract"]["production_paths"] =
            json!(["app/Http/Controllers/ReadyController.php"]);
        snapshot["baseline"]["files"]["artisan"] = json!("b".repeat(64));
    });
    retarget(&fixture, &unicode.id, |snapshot| {
        snapshot["preview"]["contract"]["name"] =
            json!("Bereitschaft \u{e9}\u{4e2d}\u{1f600} \"quoted\" / slash");
        snapshot["preview"]["contract"]["extra"] =
            json!({"empty": {}, "float": 1.5, "zero": 0.0, "list": [1, 2]});
    });
    for (scenario, code) in [
        (&*digest_column, Some("ARTIFACT_DIGEST_MISMATCH")),
        (&*snapshot_edit, Some("ARTIFACT_DIGEST_MISMATCH")),
        (&*pack_changed, Some("INSTRUCTION_DIGEST_CHANGED")),
        (&*planning, Some("PLAN_REVISION_STALE")),
        (&*plan_deleted, None),
        (&*environment, Some("STALE_EVIDENCE")),
        (&*baseline_files, Some("CAPABILITY_DENIED")),
        (&*contract_scope, Some("CAPABILITY_DENIED")),
        (&*unicode, None),
    ] {
        let state = parity(&fixture, scenario);
        if let Some(code) = code {
            assert_eq!(state["guard_error"], code, "{}", scenario.name);
        }
    }
}

#[test]
fn unknown_revisions_and_bad_input_match_php() {
    let Some(fixture) = fixture() else { return };
    let mut scenarios = plan_scenarios(&fixture, &["known"]);
    write_tests(&fixture, &mut scenarios);
    let known = &scenarios[0].id;
    let missing = "0f0f0f0f-aaaa-4bbb-8ccc-0123456789ab";
    let mut requests = views(missing, 0);
    requests.extend(views("MISSING-not-a-uuid", 10));
    requests.extend([
        call(21, "molly_seam_read", json!({"operation": "status", "revision": "nope"})),
        call(22, "molly_seam_read", json!({"operation": "status"})),
        call(23, "molly_seam_read", json!({"operation": "preview", "revision": 5})),
        call(24, "molly_seam", json!({"operation": "report", "revision": known.to_uppercase()})),
        request(25, "prompts/get", json!({"name": "seam-instructions-prompt"})),
        request(26, "prompts/get", json!({"name": "seam-instructions-prompt", "arguments": {}})),
        request(27, "prompts/get", json!({"name": "seam-instructions-prompt", "arguments": {"revision": null}})),
        request(28, "prompts/get", json!({"name": "seam-instructions-prompt", "arguments": {"revision": ""}})),
        request(31, "prompts/get", json!({"name": "seam-instructions-prompt", "arguments": {"revision": known.to_uppercase()}})),
        request(32, "resources/read", json!({"uri": "molly://seam-runs/"})),
        request(33, "resources/read", json!({"uri": "molly://seam-runs/a%2Fb"})),
        request(34, "resources/read", json!({"uri": format!("molly://seam-runs/{known}/extra")})),
        request(35, "resources/read", json!({"uri": format!("molly://seam-runs/{}", known.to_uppercase())})),
        request(36, "resources/read", json!({"uri": "molly://seam-runs/%27%20or%201=1"})),
    ]);
    let lines = assert_parity(&fixture, "unknown revisions", &requests);
    assert!(lines[0].contains("PLAN_REVISION_STALE"), "{}", lines[0]);

    // `prompts.rs` passes only strings to `instructions_prompt`; the raw argument keeps PHP's wording.
    let args = fixture.rust_args();
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let config = molly_mcp::cli::config_from(&refs, |name| std::env::var(name).ok()).unwrap();
    let raw = |value: Value| {
        request(
            1,
            "prompts/get",
            json!({"name": "seam-instructions-prompt", "arguments": {"revision": value}}),
        )
    };
    let php = php_lines(
        &fixture,
        &[raw(json!(5)), raw(json!(-12)), raw(json!([known]))],
    );
    for (line, value) in php.iter().zip([json!(5), json!(-12), json!([known])]) {
        let expected = serde_json::from_str::<Value>(line).unwrap()["error"]["message"]
            .as_str()
            .unwrap()
            .to_owned();
        match molly_mcp::seam_runs::instructions_prompt_value(&config, Some(&value)) {
            Err(message) if value.is_number() => assert_eq!(message, expected),
            Err(message) => assert!(
                message.starts_with("SEAM_OPERATION_UNAVAILABLE"),
                "{message}"
            ),
            Ok(text) => panic!("PHP raised {expected}, Rust answered {text}"),
        }
    }
}

#[test]
fn a_database_that_is_missing_or_unreadable_fails_closed() {
    let Some(fixture) = fixture() else { return };
    let mut scenarios = plan_scenarios(&fixture, &["gone"]);
    write_tests(&fixture, &mut scenarios);
    let id = scenarios[0].id.clone();
    // A snapshot that is not an object: PHP raises an exception, Rust names the gap.
    db(&fixture)
        .execute(
            "update molly_seam_revisions set snapshot = '\"text\"' where id = ?1",
            [&id],
        )
        .unwrap();
    let rust = rust_lines(&fixture, &views(&id, 0));
    assert!(
        rust[1].contains("SEAM_OPERATION_UNAVAILABLE"),
        "{}",
        rust[1]
    );
    assert!(
        rust[4].contains("-32603") && rust[4].contains("SEAM_OPERATION_UNAVAILABLE"),
        "{}",
        rust[4]
    );
    assert!(rust[5].contains("-32603"), "{}", rust[5]);
}
