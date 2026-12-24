//! The seam `graph` operation against the PHP server: the catalogue and packs of many workspaces,
//! and one saved revision in many states. Every response line must be byte-identical.
//!
//! PHP builds the revisions (see `common::revisions`); SQL and disk edits set each state.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::revisions::{
    Attempt, Scenario, add_attempt, add_report, all_passed, contract, db, finding, make_workspace,
    plan_scenarios, retarget, sha, structured, write_tests,
};
use common::{Fixture, assert_parity, call};
use rusqlite::params;
use serde_json::{Value, json};

const TARGET: &str = "app/Http/Controllers/ReadyController.php";
const CLASS: &str = "<?php\n\nnamespace App\\Http\\Controllers;\n\nclass ReadyController\n{\n    public function __invoke()\n    {\n        return ['ready' => true];\n    }\n}\n";

fn fixture() -> Option<Fixture> {
    match Fixture::build() {
        Ok(fixture) => Some(fixture),
        Err(reason) => {
            eprintln!("SKIPPED parity_seam_graph: the PHP oracle is unavailable: {reason}");
            None
        }
    }
}

/// `graph` through `molly_seam_read` and `molly_seam`.
fn graph(id: i64, workspace: &Path, revision: Option<&str>) -> Vec<Value> {
    let mut arguments = json!({"operation": "graph", "workspace": workspace});
    if let Some(revision) = revision {
        arguments["revision"] = json!(revision);
    }
    vec![
        call(id, "molly_seam_read", arguments.clone()),
        call(id + 1, "molly_seam", arguments),
    ]
}

fn graphs(workspace: &Path, revision: Option<&str>) -> Vec<Value> {
    graph(1, workspace, revision)
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Copies a bundled pack into the workspace as an application override.
fn override_pack(workspace: &Path, from: &str, to: &str) -> PathBuf {
    let source = common::repo_root().join("resources/seams/packs").join(from);
    let target = workspace.join("resources/molly/seams").join(to);
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    let status = Command::new("cp")
        .arg("-R")
        .arg(&source)
        .arg(&target)
        .status()
        .unwrap();
    assert!(status.success());
    target
}

fn edit_json(path: &Path, change: impl FnOnce(&mut Value)) {
    let mut value: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    change(&mut value);
    std::fs::write(path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
}

/// A graph response, as the first Rust line answers it.
fn graph_of(line: &str) -> Value {
    structured(line)
}

fn node<'a>(graph: &'a Value, kind: &str, key: &str) -> &'a Value {
    graph["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["type"] == kind && node["key"] == key)
        .unwrap_or_else(|| panic!("no {kind} node {key}"))
}

#[test]
fn the_catalogue_graph_matches_php() {
    let Some(fixture) = fixture() else { return };
    let ws = make_workspace(&fixture, "plain");
    let mut requests = graphs(&ws, None);
    requests.extend(graph(3, &fixture.base, None));
    let lines = assert_parity(&fixture, "catalogue graph", &requests);
    let first = graph_of(&lines[0]);
    assert!(first["nodes"].as_array().unwrap().len() > 10, "{first}");
    assert_eq!(first["coverage"]["revision"], Value::Null);
}

#[test]
fn composer_lock_variants_match_php() {
    let Some(fixture) = fixture() else { return };
    let mut requests = Vec::new();
    let mut id = 1;
    for (name, lock) in [
        (
            "lock_old",
            Some(r#"{"packages":[{"name":"laravel/framework","version":"v11.0.0"}]}"#),
        ),
        ("lock_none", None),
        ("lock_broken", Some("{not json")),
        (
            "lock_other",
            Some(r#"{"packages":[{"name":"acme/other","version":"1.0.0"}]}"#),
        ),
        ("lock_empty_object", Some("{}")),
        ("lock_list", Some("[]")),
        (
            "lock_dev",
            Some(
                r#"{"packages":[],"packages-dev":[{"name":"laravel/framework","version":"v12.4.0"}]}"#,
            ),
        ),
    ] {
        let ws = make_workspace(&fixture, name);
        match lock {
            Some(lock) => std::fs::write(ws.join("composer.lock"), lock).unwrap(),
            None => std::fs::remove_file(ws.join("composer.lock")).unwrap(),
        }
        requests.extend(graph(id, &ws, None));
        id += 2;
    }
    let lines = assert_parity(&fixture, "composer.lock variants", &requests);
    let old = graph_of(&lines[0]);
    assert_eq!(old["coverage"]["catalogue"]["executable"], 0);
}

#[test]
fn application_packs_match_php() {
    let Some(fixture) = fixture() else { return };
    let mut requests = Vec::new();
    let mut id = 1;
    let mut add = |ws: &Path| {
        requests.extend(graph(id, ws, None));
        id += 2;
    };
    // An override without changes, and one with edited instructions.
    let clean = make_workspace(&fixture, "override_clean");
    override_pack(
        &clean,
        "laravel-framework/controllers",
        "laravel-framework/controllers",
    );
    add(&clean);
    let edited = make_workspace(&fixture, "override_edited");
    let pack = override_pack(
        &edited,
        "laravel-framework/controllers",
        "laravel-framework/controllers",
    );
    write(&pack.join("instructions.md"), "# Changed locally\n");
    add(&edited);
    // The adapter is not registered.
    let adapter = make_workspace(&fixture, "override_adapter");
    let pack = override_pack(
        &adapter,
        "laravel-framework/controllers",
        "laravel-framework/controllers",
    );
    edit_json(&pack.join("manifest.json"), |m| {
        m["adapter"] = json!("grpc")
    });
    add(&adapter);
    // Plan steps: one required step removed, an extra step first, an extra one last, an unknown handler argument.
    let missing = make_workspace(&fixture, "override_missing_step");
    let pack = override_pack(
        &missing,
        "laravel-framework/controllers",
        "laravel-framework/controllers",
    );
    edit_json(&pack.join("plan.json"), |plan| {
        let steps = plan["steps"].as_array_mut().unwrap();
        steps.remove(5);
        steps[5]["after"] = json!(["post"]);
    });
    add(&missing);
    let first = make_workspace(&fixture, "override_extra_first");
    let pack = override_pack(
        &first,
        "laravel-framework/controllers",
        "laravel-framework/controllers",
    );
    edit_json(&pack.join("plan.json"), |plan| {
        let steps = plan["steps"].as_array_mut().unwrap();
        steps.insert(
            0,
            json!({"id": "extra", "handler": "app.extra", "arguments": {}, "after": []}),
        );
    });
    add(&first);
    let last = make_workspace(&fixture, "override_extra_last");
    let pack = override_pack(
        &last,
        "laravel-framework/controllers",
        "laravel-framework/controllers",
    );
    edit_json(&pack.join("plan.json"), |plan| {
        let steps = plan["steps"].as_array_mut().unwrap();
        steps.push(
            json!({"id": "extra", "handler": "app.extra", "arguments": {}, "after": ["handoff"]}),
        );
    });
    add(&last);
    let seam_handler = make_workspace(&fixture, "override_seam_handler");
    let pack = override_pack(
        &seam_handler,
        "laravel-framework/controllers",
        "laravel-framework/controllers",
    );
    edit_json(&pack.join("plan.json"), |plan| {
        let steps = plan["steps"].as_array_mut().unwrap();
        steps.push(
            json!({"id": "extra", "handler": "seam.extra", "arguments": {}, "after": ["handoff"]}),
        );
    });
    add(&seam_handler);
    let wrong = make_workspace(&fixture, "override_wrong_handler");
    let pack = override_pack(
        &wrong,
        "laravel-framework/controllers",
        "laravel-framework/controllers",
    );
    edit_json(&pack.join("plan.json"), |plan| {
        plan["steps"][2]["handler"] = json!("seam.pre");
    });
    add(&wrong);
    let arguments = make_workspace(&fixture, "override_arguments");
    let pack = override_pack(
        &arguments,
        "laravel-framework/controllers",
        "laravel-framework/controllers",
    );
    edit_json(&pack.join("plan.json"), |plan| {
        plan["steps"][0]["arguments"] = json!({"unexpected": 1});
    });
    add(&arguments);
    // The template breaks the preview rules.
    let template = make_workspace(&fixture, "override_template");
    let pack = override_pack(
        &template,
        "laravel-framework/controllers",
        "laravel-framework/controllers",
    );
    write(
        &pack.join("templates/feature.pest.stub"),
        "<?php\n{{cases}}\n{{cases}}\n",
    );
    add(&template);
    let code = make_workspace(&fixture, "override_template_code");
    let pack = override_pack(
        &code,
        "laravel-framework/controllers",
        "laravel-framework/controllers",
    );
    write(
        &pack.join("templates/feature.pest.stub"),
        "<?php\necho 1;\n{{cases}}\n",
    );
    add(&code);
    // A pack that does not load: its guide comes from the bundled manifest.
    let broken = make_workspace(&fixture, "override_broken");
    let pack = override_pack(
        &broken,
        "laravel-framework/controllers",
        "laravel-framework/controllers",
    );
    std::fs::remove_file(pack.join("input.schema.json")).unwrap();
    add(&broken);
    let json_broken = make_workspace(&fixture, "override_manifest_json");
    let pack = override_pack(
        &json_broken,
        "laravel-framework/commands",
        "laravel-framework/commands",
    );
    write(&pack.join("manifest.json"), "{nope");
    add(&json_broken);
    // New packs: one maps to a catalogue guide a bundled pack already serves, one to no guide.
    let extra = make_workspace(&fixture, "override_new_packs");
    let pack = override_pack(&extra, "laravel-framework/controllers", "acme/duplicate");
    edit_json(&pack.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/duplicate");
        m["adapter"] = json!("console");
    });
    let pack = override_pack(&extra, "laravel-framework/commands", "acme/unmapped");
    edit_json(&pack.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/unmapped");
        m["source_guide_id"] = json!("MME-99999");
    });
    let pack = override_pack(&extra, "laravel-framework/commands", "acme/versioned");
    edit_json(&pack.join("manifest.json"), |m| {
        m["seam_id"] = json!("acme/versioned");
        m["package"] = json!({"name": "livewire/livewire", "versions": "^1.0"});
    });
    add(&extra);
    // An override directory that is not a directory, and an override tree behind a link.
    let file = make_workspace(&fixture, "override_file");
    write(
        &file.join("resources/molly/seams/laravel-framework/controllers"),
        "file",
    );
    add(&file);
    let linked = make_workspace(&fixture, "override_link");
    let real = fixture.root.join("real_overrides");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::create_dir_all(linked.join("resources/molly")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&real, linked.join("resources/molly/seams")).unwrap();
    add(&linked);
    let lines = assert_parity(&fixture, "application packs", &requests);
    let edited = graph_of(&lines[2]);
    assert_eq!(
        node(&edited, "pack", "laravel-framework/controllers")["metadata"]["local_changes"],
        json!(["instructions.md"])
    );
    let adapter = graph_of(&lines[2 * 2]);
    assert_eq!(
        node(&adapter, "pack", "laravel-framework/controllers")["metadata"]["capability"],
        "adapter_unregistered"
    );
    let missing = graph_of(&lines[2 * 3]);
    assert_eq!(
        node(&missing, "pack", "laravel-framework/controllers")["metadata"]["error"]["code"],
        "PLAN_STEP_NOT_ALLOWED"
    );
}

#[test]
fn input_errors_and_missing_workspaces_match_php() {
    let Some(fixture) = fixture() else { return };
    let ws = make_workspace(&fixture, "errors");
    let missing = fixture.root.join("does_not_exist");
    let file = fixture.root.join("a_file");
    std::fs::write(&file, "x").unwrap();
    let mut requests = graphs(&missing, None);
    requests.extend(graph(3, &file, None));
    requests.extend([
        call(10, "molly_seam_read", json!({"operation": "graph"})),
        call(11, "molly_seam", json!({"operation": "graph"})),
        call(12, "molly_seam_read", json!({"operation": "graph", "workspace": ws, "revision": "nope"})),
        call(13, "molly_seam_read", json!({"operation": "graph", "workspace": ws, "revision": 5})),
        call(14, "molly_seam_read", json!({"operation": "graph", "workspace": ws, "extra": 1})),
        call(15, "molly_seam_read", json!({"operation": "graph", "workspace": ws, "revision": "0f0f0f0f-aaaa-4bbb-8ccc-0123456789ab"})),
        call(16, "molly_seam", json!({"operation": "graph", "workspace": ws, "revision": "0F0F0F0F-AAAA-4BBB-8CCC-0123456789AB"})),
        call(17, "molly_seam_read", json!({"operation": "graph", "workspace": 5})),
    ]);
    let lines = assert_parity(&fixture, "graph errors", &requests);
    assert!(lines[0].contains("WORKSPACE_INVALID"), "{}", lines[0]);
    assert!(lines[9].contains("PLAN_REVISION_STALE"), "{}", lines[9]);
}

fn revision_requests(scenarios: &[&Scenario]) -> Vec<Value> {
    let mut requests = Vec::new();
    for (index, scenario) in scenarios.iter().enumerate() {
        requests.extend(graph(
            index as i64 * 2 + 1,
            &scenario.workspace,
            Some(&scenario.id),
        ));
    }
    requests
}

fn put_target(scenario: &Scenario) {
    write(&scenario.workspace.join(TARGET), CLASS);
}

#[test]
fn revisions_in_each_state_match_php() {
    let Some(fixture) = fixture() else { return };
    let mut scenarios = plan_scenarios(
        &fixture,
        &[
            "fresh",
            "written",
            "ready",
            "blocked",
            "active",
            "done",
            "cancelled",
            "cancelling",
            "superseded",
            "with_target",
        ],
    );
    let (fresh, rest) = scenarios.split_first_mut().unwrap();
    write_tests(&fixture, rest);
    let [
        written,
        ready,
        blocked,
        active,
        done,
        cancelled,
        cancelling,
        superseded,
        with_target,
    ] = rest
    else {
        panic!("nine scenarios")
    };
    all_passed(&fixture, ready, "pre");
    add_attempt(&fixture, blocked, Attempt::pass("harness"));
    add_attempt(
        &fixture,
        blocked,
        Attempt {
            step: "pre",
            status: "failed",
            state: Some("FAIL"),
            artifact: Some("fail"),
            observed: json!({"classification": {"classification": "missing_behavior"}, "historical_red": true}),
        },
    );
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
    all_passed(&fixture, done, "handoff");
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
    for id in [&cancelled.id, &cancelling.id] {
        connection
            .execute("update molly_seam_revisions set cancel_requested_at = '2026-12-03 09:00:00' where id = ?1", [id])
            .unwrap();
    }
    add_attempt(&fixture, superseded, Attempt::pass("harness"));
    connection
        .execute(
            "insert into molly_seam_revisions (id, plan_id, seam_id, number, digest, snapshot, created_at, updated_at) \
             select '01a2a5e1-0000-7000-8000-000000000001', plan_id, seam_id, number + 1, ?2, snapshot, created_at, updated_at \
             from molly_seam_revisions where id = ?1",
            params![superseded.id, sha(b"newer")],
        )
        .unwrap();
    // The target file exists, with the class declared in it.
    put_target(with_target);
    all_passed(&fixture, with_target, "cleanup");
    let acknowledged = json!({"recipient": "agent", "candidate_digest": "c".repeat(64), "at": "2026-12-03T10:00:00+00:00"});
    connection
        .execute(
            "update molly_seam_revisions set handoff_acknowledgement = ?1 where id = ?2",
            params![acknowledged.to_string(), done.id],
        )
        .unwrap();
    let all: Vec<&Scenario> = std::iter::once(&*fresh)
        .chain([
            &*written,
            &*ready,
            &*blocked,
            &*active,
            &*done,
            &*cancelled,
            &*cancelling,
            &*superseded,
            &*with_target,
        ])
        .collect();
    let mut requests = revision_requests(&all);
    // The workspace is resolved with realpath, so a trailing slash or a dot segment names the same one.
    for (index, suffix) in ["/", "/./", "/../ready"].into_iter().enumerate() {
        let path = format!("{}{suffix}", ready.workspace.display());
        let path = if suffix == "/../ready" {
            format!(
                "{}/../{}",
                ready.workspace.display(),
                ready.workspace.file_name().unwrap().to_string_lossy()
            )
        } else {
            path
        };
        requests.extend(graph(
            100 + index as i64 * 2,
            Path::new(&path),
            Some(&ready.id),
        ));
    }
    let lines = assert_parity(&fixture, "revision states", &requests);
    let statuses: Vec<String> = (0..all.len())
        .map(|index| {
            let graph = graph_of(&lines[index * 2]);
            graph["coverage"]["revision"]["snapshot"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert!(
        statuses.iter().all(|status| status == "verified"),
        "{statuses:?}"
    );
    let revision_status: Vec<Value> = all
        .iter()
        .enumerate()
        .map(|(index, scenario)| {
            node(&graph_of(&lines[index * 2]), "revision", &scenario.id)["metadata"]["status"]
                .clone()
        })
        .collect();
    assert_eq!(
        revision_status,
        [
            "preview",
            "ready",
            "ready",
            "blocked",
            "ready",
            "completed",
            "cancelled",
            "cancelling",
            "superseded",
            "ready"
        ]
    );
    let target = graph_of(&lines[9 * 2]);
    assert_eq!(
        node(&target, "symbol", "App\\Http\\Controllers\\ReadyController")["metadata"]["resolution"],
        "resolved"
    );
}

#[test]
fn attempts_reviews_and_findings_match_php() {
    let Some(fixture) = fixture() else { return };
    let mut scenarios = plan_scenarios(
        &fixture,
        &[
            "reviews",
            "no_task",
            "truncated",
            "findings_cap",
            "rejected_reviews",
        ],
    );
    let (first, rest) = scenarios.split_first_mut().unwrap();
    let (no_task, rest) = rest.split_first_mut().unwrap();
    write_tests(&fixture, std::slice::from_mut(first));
    write_tests(&fixture, rest);
    let [truncated, cap, rejected] = rest else {
        panic!("three scenarios")
    };
    put_target(first);
    let artifact = json!([]);
    let scoped = "routes/web.php";
    // One seam attempt with every kind of finding, and checks in each state.
    let review = json!({
        "checks": {
            "A": {"status": "clean", "evidence": "No stored derived data."},
            "B": {"status": "findings", "evidence": "One branch."},
            "C": {"status": "unknown"},
            "D": "text",
            "E": {"evidence": "no status"},
            "F": null,
        },
        "findings": [
            finding(json!("A"), json!(TARGET), json!(5)),
            finding(json!("B"), json!(scoped), json!(1)),
            finding(json!("C"), json!("app/Other.php"), json!(3)),
            finding(json!("D"), json!(scoped), json!(0)),
            finding(json!("E"), json!(scoped), json!("4")),
            finding(json!("F"), json!(scoped), json!(2.5)),
            finding(json!("Z"), json!(scoped), json!(2)),
            finding(Value::Null, json!(scoped), json!(2)),
            finding(json!("G"), Value::Null, json!(2)),
            "not an object",
            ["a", "list"],
            {"code": "A", "path": scoped, "line": 9007199254740993_i64, "problem": 5},
            {"code": "A", "path": scoped, "line": 3, "problem": "uni \u{e9}\u{4e2d} / slash \"quoted\""},
        ],
    });
    add_report(
        &fixture,
        first,
        "completed",
        &json!({"seam": {"step_id": "harness", "artifacts": artifact}, "step_result": {"state": "PASS", "observed": {}, "error": null, "duration_ms": 7},
            "review": review}),
    );
    // A task run that is not a seam attempt, with a review whose findings are an object.
    add_report(
        &fixture,
        first,
        "completed",
        &json!({"review": {"checks": {"A": {"status": "clean", "evidence": null}}, "findings": {"first": finding(json!("A"), json!(scoped), json!(2)), "9": finding(json!("B"), json!(scoped), json!(1))}}}),
    );
    // Reviews that are empty or not arrays, a report that is empty, and a failed run.
    add_report(
        &fixture,
        first,
        "failed",
        &json!({"review": {}, "seam": {"step_id": "pre"}}),
    );
    add_report(&fixture, first, "failed", &json!({"review": "text"}));
    add_report(&fixture, first, "failed", &json!({}));
    add_report(
        &fixture,
        first,
        "completed",
        &json!({"review": {"findings": "text", "checks": []}}),
    );
    add_report(
        &fixture,
        first,
        "completed",
        &json!({"seam": {"step_id": "lock", "artifacts": []}, "step_result": {"state": "FAIL", "observed": {}, "error": {"code": "E1"}},
            "review": {"findings": [finding(json!("A"), json!("tests/Feature/ReadinessTest.php"), json!(3))]}}),
    );
    // A report with a secret in a finding.
    add_report(
        &fixture,
        first,
        "completed",
        &json!({"review": {"findings": [finding(json!("A"), json!(scoped), json!(1)), {"code": "A", "path": scoped, "line": 1, "problem": "token ghp_abcdefghijklmnopqrstuvwxyz0123456789 found"}]}}),
    );
    let _ = no_task;
    // More attempts than the graph keeps, and more findings than it keeps.
    for index in 0..205 {
        let report = json!({"seam": {"step_id": "harness", "artifacts": []}, "step_result": {"state": "PASS", "observed": {}, "error": null}, "n": index});
        add_report(&fixture, truncated, "completed", &report);
    }
    let many = |count: usize| -> Value {
        json!({"review": {"findings": (0..count).map(|n| finding(json!("A"), json!(scoped), json!(n + 1))).collect::<Vec<_>>()}})
    };
    add_report(&fixture, cap, "completed", &many(300));
    add_report(&fixture, cap, "completed", &many(300));
    add_report(&fixture, cap, "completed", &many(10));
    // A rejected snapshot still projects attempts and their reviews.
    add_report(
        &fixture,
        rejected,
        "completed",
        &json!({"seam": {"step_id": "harness", "artifacts": []}, "step_result": {"state": "PASS"}, "review": review_for_rejected()}),
    );
    db(&fixture)
        .execute(
            "update molly_seam_revisions set digest = ?1 where id = ?2",
            params![sha(b"other"), rejected.id],
        )
        .unwrap();
    let all: Vec<&Scenario> = vec![&*first, &*no_task, &*truncated, &*cap, &*rejected];
    let lines = assert_parity(&fixture, "attempts and findings", &revision_requests(&all));
    let reviews = graph_of(&lines[0]);
    assert_eq!(reviews["coverage"]["revision"]["findings"], 18);
    let truncated = graph_of(&lines[4]);
    assert_eq!(truncated["coverage"]["revision"]["attempts"], 200);
    assert_eq!(
        truncated["coverage"]["revision"]["attempts_truncated"],
        true
    );
    let cap = graph_of(&lines[6]);
    assert_eq!(cap["coverage"]["revision"]["findings"], 500);
    assert_eq!(cap["coverage"]["revision"]["findings_truncated"], true);
    let rejected = graph_of(&lines[8]);
    assert_eq!(rejected["coverage"]["revision"]["snapshot"], "rejected");
}

fn review_for_rejected() -> Value {
    json!({"checks": {"A": {"status": "findings", "evidence": "e"}},
        "findings": [finding(json!("A"), json!("routes/web.php"), json!(2))]})
}

#[test]
fn drift_and_changed_snapshots_match_php() {
    let Some(fixture) = fixture() else { return };
    let names = [
        "scope_file",
        "test_changed",
        "test_missing",
        "workspace_gone",
        "digest_column",
        "snapshot_edit",
        "pack_changed",
        "planning_changed",
        "plan_deleted",
        "stale_post",
        "changed_file",
        "no_artifacts",
        "target_changed",
        "dup_cases",
        "control_unknown_case",
        "control_outside",
        "two_cases",
        "verification_path",
        "unicode_contract",
        "mismatch",
    ];
    let mut scenarios = plan_scenarios(&fixture, &names);
    write_tests(&fixture, &mut scenarios);
    let [
        scope_file,
        test_changed,
        test_missing,
        gone,
        digest_column,
        snapshot_edit,
        pack_changed,
        planning,
        plan_deleted,
        stale_post,
        changed_file,
        no_artifacts,
        target_changed,
        dup_cases,
        control_unknown,
        control_outside,
        two_cases,
        verification_path,
        unicode,
        mismatch,
    ] = &mut scenarios[..]
    else {
        panic!("twenty scenarios")
    };
    for scenario in [&*scope_file, &*target_changed] {
        put_target(scenario);
    }
    for scenario in [
        &mut *scope_file,
        &mut *test_changed,
        &mut *test_missing,
        &mut *gone,
        &mut *changed_file,
        &mut *target_changed,
    ] {
        all_passed(&fixture, scenario, "harness");
    }
    std::fs::write(scope_file.workspace.join("artisan"), "<?php // changed").unwrap();
    let test_path = "tests/Feature/ReadinessTest.php";
    std::fs::write(test_changed.workspace.join(test_path), "<?php // edited").unwrap();
    std::fs::remove_file(test_missing.workspace.join(test_path)).unwrap();
    let moved = gone.workspace.with_file_name("graph_workspace_moved_away");
    // The workspace is moved after the graph is read, so keep its path for the request.
    let _ = &moved;
    let connection = db(&fixture);
    connection
        .execute(
            "update molly_seam_revisions set digest = ?1 where id = ?2",
            params![sha(b"other"), digest_column.id],
        )
        .unwrap();
    let text: String = connection
        .query_row(
            "select snapshot from molly_seam_revisions where id = ?1",
            [&snapshot_edit.id],
            |row| row.get(0),
        )
        .unwrap();
    connection
        .execute(
            "update molly_seam_revisions set snapshot = ?1 where id = ?2",
            params![
                text.replacen("Readiness", "Readiness!", 1),
                snapshot_edit.id
            ],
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
    let mut post = Attempt::pass("post");
    post.observed = json!({"candidate": {"tree_digest": "0".repeat(64)}});
    add_attempt(&fixture, stale_post, post);
    let run = add_attempt(&fixture, changed_file, Attempt::pass("pre"));
    std::fs::write(
        changed_file
            .workspace
            .join(format!(".molly/seam/{run}/result.json")),
        "changed",
    )
    .unwrap();
    add_attempt(
        &fixture,
        no_artifacts,
        Attempt {
            artifact: None,
            ..Attempt::pass("harness")
        },
    );
    // The target file changes after its baseline: a declaration that moves.
    write(
        &target_changed.workspace.join(TARGET),
        "<?php\n\n// moved\nnamespace App\\Http\\Controllers;\nfinal class ReadyController {}\n",
    );
    retarget(&fixture, &dup_cases.id, |snapshot| {
        let case = snapshot["preview"]["contract"]["cases"][0].clone();
        let mut other = case;
        other["description"] = json!("another description");
        snapshot["preview"]["contract"]["cases"] =
            json!([snapshot["preview"]["contract"]["cases"][0].clone(), other]);
    });
    retarget(&fixture, &control_unknown.id, |snapshot| {
        snapshot["preview"]["contract"]["negative_control"]["case_id"] = json!("nope")
    });
    retarget(&fixture, &control_outside.id, |snapshot| {
        snapshot["preview"]["contract"]["negative_control"] =
            json!({"path": "app/Other.php", "find": 5})
    });
    retarget(&fixture, &two_cases.id, |snapshot| {
        let mut other = snapshot["preview"]["contract"]["cases"][0].clone();
        other["id"] = json!("second");
        other["description"] = json!("second case");
        other["uri"] = json!("/second");
        other["extra"] = json!({"empty": {}, "list": [1, 2]});
        other["before"] = json!({});
        snapshot["preview"]["contract"]["cases"]
            .as_array_mut()
            .unwrap()
            .push(other);
    });
    retarget(&fixture, &verification_path.id, |snapshot| {
        snapshot["preview"]["contract"]["verification_path"] = json!("historical_red")
    });
    retarget(&fixture, &unicode.id, |snapshot| {
        snapshot["preview"]["contract"]["name"] =
            json!("Bereitschaft \u{e9}\u{4e2d}\u{1f600} \"quoted\" / slash");
        snapshot["preview"]["contract"]["symbol"] =
            json!("App\\Http\\Controllers\\Bereitschaft\u{e9}");
    });
    let mut all: Vec<&Scenario> = vec![
        &*scope_file,
        &*test_changed,
        &*test_missing,
        &*digest_column,
        &*snapshot_edit,
        &*pack_changed,
        &*planning,
        &*plan_deleted,
        &*stale_post,
        &*changed_file,
        &*no_artifacts,
        &*target_changed,
        &*dup_cases,
        &*control_unknown,
        &*control_outside,
        &*two_cases,
        &*verification_path,
        &*unicode,
    ];
    let lines = assert_parity(
        &fixture,
        "drift and changed snapshots",
        &revision_requests(&all),
    );
    let guard: Vec<(String, Value)> = all
        .iter()
        .enumerate()
        .map(|(index, scenario)| {
            let graph = graph_of(&lines[index * 2]);
            (scenario.name.clone(), graph["freshness"]["reason"].clone())
        })
        .collect();
    let reason = |name: &str| {
        guard
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, r)| r.clone())
    };
    assert_eq!(
        reason("scope_file"),
        Some(json!("CAPABILITY_DENIED")),
        "{guard:?}"
    );
    assert_eq!(reason("test_changed"), Some(json!("TEST_DIGEST_CHANGED")));
    assert_eq!(
        reason("digest_column"),
        Some(json!("SNAPSHOT_DIGEST_MISMATCH"))
    );
    assert_eq!(
        reason("snapshot_edit"),
        Some(json!("SNAPSHOT_DIGEST_MISMATCH"))
    );
    assert_eq!(
        reason("pack_changed"),
        Some(json!("INSTRUCTION_DIGEST_CHANGED"))
    );
    assert_eq!(reason("stale_post"), Some(json!("STALE_EVIDENCE")));
    // Moving the workspace away: the revision is asked for by the moved path, and the old path is gone.
    std::fs::rename(&gone.workspace, &moved).unwrap();
    let mut requests = graph(1, &gone.workspace, Some(&gone.id));
    requests.extend(graph(3, &moved, Some(&gone.id)));
    assert_parity(&fixture, "moved workspace", &requests);
    // A revision asked for with another workspace.
    all.clear();
    let other = make_workspace(&fixture, "other_workspace");
    let mut requests = graph(1, &other, Some(&mismatch.id));
    requests.extend(graph(3, &fixture.base, Some(&mismatch.id)));
    requests.extend(graph(5, &other, Some(&digest_column.id)));
    let lines = assert_parity(&fixture, "workspace mismatch", &requests);
    assert!(lines[0].contains("WORKSPACE_MISMATCH"), "{}", lines[0]);
    // A rejected snapshot is read for nothing, its workspace included.
    assert!(
        lines[4].contains("SNAPSHOT_DIGEST_MISMATCH"),
        "{}",
        lines[4]
    );
}

#[test]
fn target_files_match_php() {
    let Some(fixture) = fixture() else { return };
    let names = [
        "target_missing",
        "target_ambiguous",
        "target_unterminated",
        "target_syntax",
        "target_link",
        "target_big",
        "target_dir",
        "target_other_name",
        "target_namespace_braces",
        "target_unsupported",
        "target_crlf",
        "target_enum",
        "target_html",
        "target_odd_strings",
        "target_cr_only",
    ];
    let mut scenarios = plan_scenarios(&fixture, &names);
    write_tests(&fixture, &mut scenarios);
    let [
        missing,
        ambiguous,
        unterminated,
        syntax,
        link,
        big,
        dir,
        other,
        braces,
        unsupported,
        crlf,
        enum_case,
        html,
        odd_strings,
        cr_only,
    ] = &mut scenarios[..]
    else {
        panic!("fifteen scenarios")
    };
    let target = |scenario: &Scenario| scenario.workspace.join(TARGET);
    write(
        &target(ambiguous),
        "<?php\nnamespace App\\Http\\Controllers;\nclass ReadyController {}\nclass ReadyController {}\n",
    );
    write(
        &target(unterminated),
        "<?php\nnamespace App\\Http\\Controllers;\nclass ReadyController {\n    public function a() {\n",
    );
    write(
        &target(syntax),
        "<?php\n\n/** Docblock with } and { */\nnamespace App\\Http\\Controllers;\n\nuse Illuminate\\Http\\Request;\n\n#[Attribute]\nfinal class ReadyController extends Base implements A, B\n{\n    // a } comment\n    # another } one\n    public string $text = '}';\n    public string $other = \"{$this->text} and ${name} and \\\" }\";\n    public function __invoke(Request $request)\n    {\n        $x = <<<EOT\n  } text {$request->a['b']}\n  EOT;\n        $y = <<<'NOW'\n}\nNOW;\n        $z = Foo::class;\n        $o = new class { public function a() {} };\n        return $request->class;\n    }\n}\n",
    );
    #[cfg(unix)]
    {
        let real = link.workspace.join("elsewhere.php");
        write(&real, CLASS);
        std::fs::create_dir_all(target(link).parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&real, target(link)).unwrap();
    }
    write(
        &target(big),
        &format!(
            "<?php\nclass ReadyController {{}}\n// {}\n",
            "x".repeat(70_000)
        ),
    );
    std::fs::create_dir_all(target(dir)).unwrap();
    write(
        &target(other),
        "<?php\nnamespace Other;\nclass ReadyController {}\n",
    );
    write(
        &target(braces),
        "<?php\nnamespace App\\Http\\Controllers {\n    class ReadyController {\n    }\n}\n",
    );
    write(
        &target(unsupported),
        "<?php\nnamespace App\\Http\\Controllers;\nclass ReadyController {}\n$open = 'never closed;\n",
    );
    write(
        &target(crlf),
        "<?php\r\nnamespace App\\Http\\Controllers;\r\n\r\nclass ReadyController\r\n{\r\n}\r\n",
    );
    write(
        &target(enum_case),
        "<?php\n\ndeclare(strict_types=1);\n\nnamespace App\\Http\\Controllers;\n\nenum ReadyController: string implements HasLabel\n{\n    case A = 'a';\n\n    public function enum(): string\n    {\n        return $this->class;\n    }\n}\n",
    );
    write(
        &target(html),
        "<html>\n<?php\nnamespace App\\Http\\Controllers;\ninterface ReadyController\n{\n    public function a(): string; // end ?>\n<p>}</p>\n<?php } ?>\ntail {\n",
    );
    write(
        &target(odd_strings),
        "<?php\nnamespace App\\Http\\Controllers;\n\nabstract class ReadyController\n{\n    public $a = '\\\\';\n    public $b = \"\\{$x} {\";\n    public $c = `ls {$dir}`;\n    public $d = \"a\\\"{$y[\"k\"]}\";\n    # comment with } and ?> inside\n    public function f() { return \"{$this->g(function () { return 1; })}\"; }\n}\n",
    );
    write(
        &target(cr_only),
        "<?php\rnamespace App\\Http\\Controllers;\r\rtrait ReadyController\r{\r}\r",
    );
    let all: Vec<&Scenario> = vec![
        &*missing,
        &*ambiguous,
        &*unterminated,
        &*syntax,
        &*link,
        &*big,
        &*dir,
        &*other,
        &*braces,
        &*crlf,
        &*enum_case,
        &*html,
        &*odd_strings,
        &*cr_only,
    ];
    let lines = assert_parity(&fixture, "target files", &revision_requests(&all));
    let resolution = |index: usize| {
        let graph = graph_of(&lines[index * 2]);
        node(&graph, "symbol", "App\\Http\\Controllers\\ReadyController")["metadata"].clone()
    };
    assert_eq!(resolution(0)["resolution"], "missing");
    assert_eq!(resolution(1)["resolution"], "ambiguous");
    assert_eq!(resolution(2)["resolution"], "unterminated");
    assert_eq!(resolution(3)["resolution"], "resolved");
    assert_eq!(resolution(5)["resolution"], "unreadable");
    assert_eq!(resolution(9)["start_line"], 4);
    assert_eq!(resolution(10)["resolution"], "resolved");
    assert_eq!(resolution(11)["resolution"], "resolved");
    // PHP reads `"\{$x} {"` as an open brace that nothing closes, and the lexer agrees.
    assert_eq!(resolution(12)["resolution"], "unterminated");
    assert_eq!(resolution(13)["resolution"], "resolved");
    // Source the declaration lexer does not reproduce fails closed instead of answering.
    let rust = common::rust_lines(&fixture, &revision_requests(&[&*unsupported]));
    assert!(
        rust[0].contains("SEAM_OPERATION_UNAVAILABLE"),
        "{}",
        rust[0]
    );
    let _ = contract();
}

#[test]
fn every_step_state_and_artifact_check_match_php() {
    let Some(fixture) = fixture() else { return };
    let mut scenarios = plan_scenarios(&fixture, &["steps_all", "steps_odd", "steps_historical"]);
    write_tests(&fixture, &mut scenarios);
    let [all, odd, historical] = &mut scenarios[..] else {
        panic!("three scenarios")
    };
    all_passed(&fixture, all, "handoff");
    // Odd results: a review state, a missing artifact list, a changed file, and a float duration.
    add_attempt(&fixture, odd, Attempt::pass("harness"));
    let run = add_attempt(&fixture, odd, Attempt::pass("pre"));
    std::fs::write(
        odd.workspace.join(format!(".molly/seam/{run}/result.json")),
        "changed",
    )
    .unwrap();
    add_attempt(
        &fixture,
        odd,
        Attempt {
            state: Some("REVIEW_REQUIRED"),
            status: "completed",
            ..Attempt::pass("lock")
        },
    );
    add_attempt(
        &fixture,
        odd,
        Attempt {
            artifact: None,
            ..Attempt::pass("implementation")
        },
    );
    // A recorded red run that names its history, with a structured value.
    add_attempt(&fixture, historical, Attempt::pass("harness"));
    add_report(
        &fixture,
        historical,
        "completed",
        &json!({"seam": {"step_id": "pre", "artifacts": []}, "step_result": {"state": "FAIL", "observed": {},
            "expected": {"historical_red": {"commit": "abc", "empty": {}, "list": [1, 2.5]}}, "error": {"code": "E2", "message": "m"}, "duration_ms": 3}}),
    );
    let requests = revision_requests(&[&*all, &*odd, &*historical]);
    let lines = assert_parity(&fixture, "step states", &requests);
    let recorded = graph_of(&lines[4]);
    assert_eq!(
        node(&recorded, "revision", &historical.id)["metadata"]["historical_red"]["commit"],
        "abc"
    );
    let graph = graph_of(&lines[2]);
    let states = &graph["coverage"]["revision"]["states"];
    assert!(
        states.as_object().is_some_and(|states| states.len() > 1),
        "{states}"
    );
}
