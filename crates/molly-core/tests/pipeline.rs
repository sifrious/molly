use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use serde_json::{Value, json};

const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const REPO: &str = "owner/project";

fn start(db: &Path, event: Value, worker: Option<&str>) -> Child {
    let mut child = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .arg("pipeline")
        .arg(db)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start pipeline");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            json!({"event": event, "next_worker": worker})
                .to_string()
                .as_bytes(),
        )
        .unwrap();
    child
}
fn finish(child: Child) -> Value {
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}
fn run(db: &Path, event: Value, worker: Option<&str>) -> Value {
    finish(start(db, event, worker))
}
fn claim(worker: &str) -> Value {
    json!({"event":"claim", "worker":worker})
}
fn enter(ticket: &str, path: &str, dependencies: &[&str]) -> Value {
    json!({"event":"enqueue","spec":{"ticket":ticket,"repo":REPO,"writes":[path],"dependencies":dependencies,"required_checks":["tests","lint"]}})
}
fn built(ticket: &str, attempt: u32, worker: &str, sha: &str) -> Value {
    json!({"event":"built","ticket":ticket,"attempt":attempt,"worker":worker,"repo":REPO,"sha":sha})
}
fn pushed(ticket: &str, attempt: u32, sha: &str) -> Value {
    json!({"event":"pushed","ticket":ticket,"attempt":attempt,"repo":REPO,"sha":sha})
}
fn ci(ticket: &str, attempt: u32, repo: &str, sha: &str, check: &str, success: bool) -> Value {
    json!({"event":"ci","ticket":ticket,"attempt":attempt,"repo":repo,"sha":sha,"check":check,"success":success})
}

#[test]
fn r1_r7_r9_r10_build_hands_off_while_ci_reserves_and_only_exact_required_checks_release() {
    let root = molly_verify::scratch_dir("pipeline-handoff");
    std::fs::create_dir_all(&root).unwrap();
    let db = root.join("pipeline.sqlite");
    for event in [
        enter("A", "src/pkg", &[]),
        enter("C", "src/pkg/item.rs", &[]),
        enter("D", "deps.rs", &["A"]),
        enter("B", "other.rs", &[]),
    ] {
        assert_eq!(run(&db, event, None)["changed"], true);
    }
    assert_eq!(
        run(&db, claim("worker-one"), None)["claim"]["spec"]["ticket"],
        "A"
    );
    let recovered = run(&db, claim("worker-one"), None);
    assert_eq!(recovered["changed"], false);
    assert_eq!(recovered["claim"]["spec"]["ticket"], "A");
    assert_eq!(recovered["claim"]["attempt"], 1);
    assert_eq!(
        run(&db, built("A", 1, "worker-one", SHA), Some("worker-one"))["claim"]["spec"]["ticket"],
        "B"
    );
    assert_eq!(
        run(&db, built("A", 1, "worker-one", SHA), Some("third"))["changed"],
        false
    );
    assert_eq!(run(&db, claim("third"), None)["claim"], Value::Null);
    for event in [
        ci("A", 1, REPO, OTHER, "tests", true),
        ci("A", 1, "other/project", SHA, "tests", true),
        ci("A", 2, REPO, SHA, "tests", true),
        ci("A", 1, REPO, SHA, "unknown", true),
    ] {
        assert_eq!(run(&db, event, Some("third"))["changed"], false);
    }
    assert_eq!(run(&db, pushed("A", 1, OTHER), None)["changed"], false);
    let early = ci("A", 1, REPO, SHA, "tests", true);
    assert_eq!(run(&db, early, None)["changed"], false);
    assert_eq!(run(&db, pushed("A", 1, SHA), None)["changed"], true);
    assert_eq!(run(&db, pushed("A", 1, SHA), None)["changed"], false);
    let pass = ci("A", 1, REPO, SHA, "tests", true);
    assert_eq!(run(&db, pass.clone(), Some("third"))["claim"], Value::Null);
    assert_eq!(run(&db, pass, Some("third"))["changed"], false);
    let failed = ci("A", 1, REPO, SHA, "lint", false);
    assert_eq!(run(&db, failed, Some("third"))["claim"], Value::Null);
    assert_eq!(run(&db, claim("third"), None)["claim"], Value::Null);
    let retry = json!({"event":"retry","ticket":"A","attempt":1});
    assert_eq!(run(&db, retry, Some("third"))["claim"]["attempt"], 2);
    assert_eq!(
        run(&db, built("A", 2, "third", OTHER), None)["changed"],
        true
    );
    assert_eq!(run(&db, pushed("A", 2, OTHER), None)["changed"], true);
    assert_eq!(
        run(&db, ci("A", 1, REPO, SHA, "lint", true), None)["changed"],
        false
    );
    assert_eq!(
        run(&db, ci("A", 2, REPO, OTHER, "tests", true), None)["changed"],
        true
    );
    assert_eq!(
        run(&db, ci("A", 2, REPO, OTHER, "lint", true), Some("third"))["claim"]["spec"]["ticket"],
        "C"
    );
    assert_eq!(
        run(&db, claim("fourth"), None)["claim"]["spec"]["ticket"],
        "D"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn r8_two_real_processes_cannot_claim_the_same_ticket() {
    let root = molly_verify::scratch_dir("pipeline-concurrency");
    std::fs::create_dir_all(&root).unwrap();
    let db = root.join("pipeline.sqlite");
    run(&db, enter("A", "a.rs", &[]), None);
    let left = start(&db, claim("left"), None);
    let right = start(&db, claim("right"), None);
    assert_eq!(
        [finish(left), finish(right)]
            .iter()
            .filter(|result| result["claim"].is_object())
            .count(),
        1
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn triaged_retry_binds_failure_and_fresh_evidence_without_releasing_reservations() {
    let root = molly_verify::scratch_dir("pipeline-triaged");
    std::fs::create_dir_all(&root).unwrap();
    let db = root.join("pipeline.sqlite");
    for event in [
        enter("A", "src/one", &[]),
        enter("B", "src/one/file", &[]),
        enter("C", "src/two", &[]),
    ] {
        assert_eq!(run(&db, event, None)["changed"], true);
    }
    run(&db, claim("left"), None);
    assert_eq!(
        run(&db, claim("right"), None)["claim"]["spec"]["ticket"],
        "C"
    );
    let failed = |attempt| json!({"event":"build_failed","ticket":"A","attempt":attempt,"repo":REPO,"worker":"left","reason":"run_failed"});
    let triage = |attempt, digest: String| {
        json!({
            "event":"triaged_retry","ticket":"A","attempt":attempt,"repo":REPO,"classification":"retryable",
            "failure":{"reason":"run_failed"},"evidence_sha256":digest
        })
    };
    assert_eq!(run(&db, triage(1, "a".repeat(64)), None)["changed"], false);
    run(&db, failed(1), None);
    assert!(run(&db, claim("spare"), None)["claim"].is_null());
    assert_eq!(run(&db, triage(2, "a".repeat(64)), None)["changed"], false);
    let retried = run(&db, triage(1, "a".repeat(64)), Some("left"));
    assert_eq!(retried["claim"]["attempt"], 2);
    assert_eq!(retried["claim"]["retry_evidence"], "a".repeat(64));
    assert_eq!(run(&db, triage(1, "b".repeat(64)), None)["changed"], false);
    run(&db, failed(2), None);
    assert_eq!(run(&db, triage(2, "a".repeat(64)), None)["changed"], false);
    assert_eq!(
        run(&db, triage(2, "b".repeat(64)), Some("left"))["claim"]["attempt"],
        3
    );
    run(&db, failed(3), None);
    assert_eq!(run(&db, triage(3, "c".repeat(64)), None)["changed"], false);
    assert!(run(&db, claim("spare"), None)["claim"].is_null());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn complete_ci_batch_is_atomic_and_only_the_current_failed_check_can_be_retried() {
    let root = molly_verify::scratch_dir("pipeline-ci-batch");
    std::fs::create_dir_all(&root).unwrap();
    let db = root.join("pipeline.sqlite");
    run(&db, enter("A", "src/one", &[]), None);
    run(&db, claim("one"), None);
    run(&db, built("A", 1, "one", SHA), None);
    run(&db, pushed("A", 1, SHA), None);
    let batch = |checks| json!({"event":"ci_batch","ticket":"A","attempt":1,"repo":REPO,"sha":SHA,"run_id":123,"run_attempt":2,"checks":checks});
    assert_eq!(
        run(&db, batch(json!({"tests":true})), None)["changed"],
        false
    );
    assert_eq!(
        run(&db, batch(json!({"tests":true,"lint":false})), None)["changed"],
        true
    );
    assert_eq!(
        run(&db, batch(json!({"tests":true,"lint":true})), None)["changed"],
        false
    );
    let retry = |check| {
        json!({"event":"triaged_retry","ticket":"A","attempt":1,"repo":REPO,"classification":"retryable",
                            "failure":{"sha":SHA,"check":check},"evidence_sha256":"d".repeat(64)})
    };
    assert_eq!(run(&db, retry("tests"), None)["changed"], false);
    assert_eq!(run(&db, retry("lint"), Some("one"))["claim"]["attempt"], 2);
    let _ = std::fs::remove_dir_all(root);
}
