//! The standalone fixtures and the parts of the coverage suite that decide from records alone:
//! the comparison of clean runs, the count of successes, and when live runs are skipped. The
//! runs themselves are in `molly-core/tests/standalone_coverage.rs`, with the real verifier.

use std::path::{Path, PathBuf};

use molly_run::standalone_suite::{
    CLEAN_RUNS, LIVE_MODEL, LIVE_URL, Transport, compare, count, fixtures, report, transport_status,
};
use molly_run::{load_task, load_workflow};
use molly_verify::sha256_hex;
use serde_json::{Value, json};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/standalone")
}

#[test]
fn the_three_fixtures_load_with_their_versions_and_distinct_inputs() {
    let found = fixtures(&root()).expect("fixtures");
    let names: Vec<&str> = found
        .iter()
        .map(|fixture| fixture.manifest.name.as_str())
        .collect();
    assert_eq!(names, ["cli-option", "normalize-sort", "optional-config"]);
    let mut inputs = Vec::new();
    for fixture in &found {
        assert_eq!(fixture.manifest.version, "1.0.0");
        assert_eq!(fixture.manifest.expected.verdict, "PASS");
        assert!(!fixture.manifest.expected.red_failing_tests.is_empty());
        for test in &fixture.manifest.expected.red_failing_tests {
            assert!(
                fixture
                    .manifest
                    .expected
                    .green_confirmed_tests
                    .contains(test),
                "{test}"
            );
        }
        let input = fixture.input_sha256().expect("digest");
        assert_eq!(
            input,
            fixture.input_sha256().expect("digest"),
            "the digest is stable"
        );
        inputs.push(input);
        assert!(
            fixture
                .reply()
                .expect("reply")
                .starts_with("```json\n{\"edits\":[{")
        );
    }
    inputs.sort();
    inputs.dedup();
    assert_eq!(inputs.len(), 3);
}

#[test]
fn each_fixture_is_an_atomic_task_whose_approved_contract_is_its_files() {
    for fixture in fixtures(&root()).expect("fixtures") {
        let name = &fixture.manifest.name;
        let (task, _) = load_task(&fixture.task()).expect("task");
        let workflow =
            load_workflow(&std::fs::read(fixture.workflow()).expect("workflow")).expect("workflow");
        assert!(workflow.requires_red(), "{name}");
        assert_eq!(task.authorized_files, ["src/lib.rs"], "{name}");
        assert!(task.protected.contains(&"tests/**".to_owned()), "{name}");
        assert_eq!(task.verification.len(), 1, "{name}");
        assert_eq!(
            task.verification[0].cmd,
            ["cargo", "test", "--offline"],
            "{name}"
        );
        let contract = task.test_contract.expect("contract");
        assert_eq!(
            contract.approved_by,
            format!("fixture standalone/{name} 1.0.0")
        );
        for (path, digest) in &contract.protected_sha256 {
            let bytes = std::fs::read(fixture.dir.join("repo").join(path)).expect(path);
            assert_eq!(
                &sha256_hex(&bytes),
                digest,
                "{name}: {path} is not the approved file"
            );
        }
    }
}

#[test]
fn the_fixture_crates_have_no_dependencies() {
    for fixture in fixtures(&root()).expect("fixtures") {
        let repo = fixture.dir.join("repo");
        let manifest = std::fs::read_to_string(repo.join("Cargo.toml")).expect("Cargo.toml");
        assert!(
            manifest.contains("[workspace]"),
            "{}",
            fixture.manifest.name
        );
        assert!(
            !manifest.contains("[dependencies]"),
            "{}",
            fixture.manifest.name
        );
        assert!(
            !manifest.contains("[dev-dependencies]"),
            "{}",
            fixture.manifest.name
        );
        let lock = std::fs::read_to_string(repo.join("Cargo.lock")).expect("Cargo.lock");
        assert_eq!(
            lock.matches("[[package]]").count(),
            1,
            "{}",
            fixture.manifest.name
        );
        assert!(
            !repo.join("target").exists(),
            "{} has build output",
            fixture.manifest.name
        );
    }
}

#[test]
fn live_runs_are_skipped_without_both_variables_or_off_loopback() {
    let missing = Transport::live_from(None, None).expect_err("skipped");
    assert!(
        missing.contains(LIVE_URL) && missing.contains(LIVE_MODEL),
        "{missing}"
    );
    let model = Some("qwen2.5-coder:7b".to_owned());
    assert!(Transport::live_from(Some("http://127.0.0.1:11434".to_owned()), None).is_err());
    assert!(Transport::live_from(Some(String::new()), model.clone()).is_err());
    let remote = Transport::live_from(
        Some("http://ollama.example.com:11434".to_owned()),
        model.clone(),
    )
    .expect_err("not loopback");
    assert!(remote.starts_with("live Ollama skipped: "), "{remote}");
    let live = Transport::live_from(Some("http://127.0.0.1:11434".to_owned()), model)
        .expect("a loopback Ollama");
    assert_eq!(live.name(), "live");
    assert!(!live.deterministic());
    assert!(Transport::Mock { url: String::new() }.deterministic());
}

/// A record with the fields that the comparison and the count read.
fn record(
    fixture: &str,
    transport: &str,
    kind: &str,
    run: &str,
    verdict: &str,
    diff: &str,
) -> Value {
    json!({
        "fixture": fixture,
        "fixture_version": "1.0.0",
        "kind": kind,
        "transport": transport,
        "deterministic": transport == "mock",
        "run_id": format!("{fixture}-{transport}-{run}"),
        "input_sha256": format!("input-of-{fixture}"),
        "workflow_sha256": format!("workflow-of-{fixture}-{transport}"),
        "clean": kind == "clean",
        "matches_expected": verdict == "PASS",
        "actual": {
            "verdict": verdict,
            "red_failing_tests": ["red"],
            "green_confirmed_tests": ["green", "red"],
            "diff_sha256": diff,
            "lock_sha256": "lock",
            "protected_sha256": {"tests/a.rs": "digest"},
        },
        "exit_status": {"run": if verdict == "PASS" { 0 } else { 1 }},
        "identity": {"lifecycle_in_order": true},
        "variance": {"wall_ms": 10, "model": "m"},
        "source_revision": {"base": format!("base-{run}")},
    })
}

#[test]
fn a_success_counts_once_per_input_whatever_else_ran() {
    let records = vec![
        record("a", "mock", "clean", "r0", "PASS", "diff"),
        record("a", "mock", "clean", "r1", "PASS", "diff"),
        record("a", "mock", "retry", "r0", "PASS", "diff"),
        record("a", "mock", "negative_control", "c0", "NOT_RUN", ""),
        record("a", "live", "clean", "r0", "PASS", "live-diff-1"),
        record("a", "live", "clean", "r1", "PASS", "live-diff-2"),
        // Two clean runs that disagree do not count.
        record("b", "mock", "clean", "r0", "PASS", "diff"),
        record("b", "mock", "clean", "r1", "FAIL", "diff"),
        // One clean run is not enough.
        record("c", "mock", "clean", "r0", "PASS", "diff"),
    ];

    let counted = count(&records);

    assert_eq!(counted["successes"], 1, "{counted}");
    assert_eq!(counted["clean_runs"], 7);
    assert_eq!(counted["distinct_inputs"], 3);
    assert_eq!(counted["counted_runs"], json!(["a-mock-r0"]));
    let why = |run_id: &str, kind: &str| {
        counted["not_counted"]
            .as_array()
            .expect("not counted")
            .iter()
            .find(|entry| entry["run_id"] == run_id && entry["kind"] == kind)
            .map(|entry| entry["why"].as_str().unwrap_or_default().to_owned())
            .unwrap_or_else(|| panic!("{run_id} {kind} is not listed: {counted}"))
    };
    assert!(why("a-mock-r1", "clean").contains("confirms that run"));
    assert!(why("a-mock-r0", "retry").starts_with("a retry"));
    assert!(why("a-mock-c0", "negative_control").starts_with("a negative control"));
    assert!(why("a-live-r0", "clean").contains("another transport"));
    assert!(why("a-live-r1", "clean").contains("another transport"));
    assert!(why("b-mock-r0", "clean").contains("did not all pass"));
    assert!(why("c-mock-r0", "clean").contains("did not all pass"));
}

#[test]
fn the_comparison_keeps_variance_visible_and_compares_a_diff_only_for_a_scripted_model() {
    let records = vec![
        record("a", "mock", "clean", "r0", "PASS", "one"),
        record("a", "mock", "clean", "r1", "PASS", "two"),
        record("a", "live", "clean", "r0", "PASS", "one"),
        record("a", "live", "clean", "r1", "PASS", "two"),
        record("a", "mock", "retry", "r0", "PASS", "three"),
    ];

    let compared = compare(&records);

    assert_eq!(compared.len(), 2, "retries are not compared");
    let group = |transport: &str| {
        compared
            .iter()
            .find(|group| group["transport"] == transport)
            .expect("group")
    };
    let live = group("live");
    assert_eq!(live["runs"], CLEAN_RUNS);
    assert_eq!(live["stable"], true, "{live}");
    assert_eq!(live["variance"][0]["diff_sha256"], "one");
    assert_eq!(live["variance"][1]["diff_sha256"], "two");
    assert_eq!(live["variance"][1]["base"], "base-r1");
    let mock = group("mock");
    assert_eq!(mock["stable"], false, "{mock}");
    assert_eq!(mock["differences"], json!(["diff_sha256"]));
}

#[test]
fn the_report_says_which_transports_ran_and_what_the_suite_does_not_show() {
    let found = fixtures(&root()).expect("fixtures");
    let transports = [
        transport_status("mock", Ok(6)),
        transport_status("live", Err("live Ollama skipped: not set".to_owned())),
    ];

    let report = report(&found, &[], &transports);

    assert_eq!(report["fixtures"].as_array().expect("fixtures").len(), 3);
    assert_eq!(
        report["transports"][0],
        json!({"transport": "mock", "status": "ran", "runs": 6})
    );
    assert_eq!(report["transports"][1]["status"], "skipped");
    assert_eq!(report["counting"]["successes"], 0);
    assert!(
        !report["limitations"]
            .as_array()
            .expect("limitations")
            .is_empty()
    );
}

#[test]
fn a_record_of_another_shape_is_compared_without_a_panic() {
    let mut odd = record("a", "mock", "clean", "r0", "PASS", "diff");
    odd["variance"] = json!(7);

    let compared = compare(&[odd]);

    assert_eq!(compared[0]["variance"][0]["run_id"], "a-mock-r0");
    assert_eq!(compared[0]["stable"], false, "one run is not enough");
}
