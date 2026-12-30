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

#[test]
fn maintenance_is_clocked_from_merge_overlaps_follow_up_and_never_replays_a_stale_pass() {
    let root = molly_verify::scratch_dir("pipeline-maintenance");
    std::fs::create_dir_all(&root).unwrap();
    let db = root.join("pipeline.sqlite");
    let owner = |event| run(&db, event, None);
    let status = |at| owner(json!({"event":"maintenance_status","ticket":"A","at":at}));
    owner(enter("A", "app", &[]));
    owner(enter("B", "app/Model", &[]));
    let plan = json!({"event":"plan_maintenance","ticket":"A","plan":{"duration_seconds":604800,"check_every_seconds":86400}});
    assert_eq!(owner(plan.clone())["changed"], true);
    assert_eq!(owner(plan)["changed"], false);
    let merged = json!({"event":"merged","ticket":"A","attempt":1,"repo":REPO,"verified_sha":SHA,"merge_sha":OTHER,"at":1000,"evidence_sha256":"a".repeat(64)});
    assert_eq!(owner(merged.clone())["changed"], false);
    owner(claim("one"));
    owner(built("A", 1, "one", SHA));
    owner(pushed("A", 1, SHA));
    let pass = json!({"event":"ci_batch","ticket":"A","attempt":1,"repo":REPO,"sha":SHA,"checks":{"lint":true,"tests":true}});
    owner(pass.clone());
    assert!(status(1000)["maintenance"].is_null());
    assert_eq!(owner(merged.clone())["changed"], true);
    assert_eq!(owner(merged)["changed"], false);
    assert_eq!(
        status(1010)["pending"],
        json!({"effect":"verify","due_at":87400,"before":605800})
    );
    let evidence = |event, at, digest: &str| json!({"event":event,"ticket":"A","attempt":1,"repo":REPO,"merge_sha":OTHER,"at":at,"evidence_sha256":digest.repeat(64)});
    let follow = evidence("maintenance_follow_up", 1100, "c");
    assert_eq!(owner(follow.clone())["changed"], false);
    let mut check = evidence("maintenance_verification", 1100, "b");
    check["terminal_failure"] = json!(false);
    assert_eq!(owner(check)["changed"], true);
    assert_eq!(owner(follow.clone())["changed"], true);
    assert_eq!(owner(follow)["changed"], false);
    let mut failure = evidence("maintenance_verification", 1200, "d");
    failure["terminal_failure"] = json!(true);
    assert_eq!(owner(failure)["changed"], true);
    assert_eq!(owner(pass)["changed"], false);
    assert_eq!(owner(pushed("A", 1, SHA))["changed"], false);
    assert!(owner(claim("two"))["claim"].is_null());
    assert_eq!(
        status(1201)["maintenance"]["terminal_failure"],
        "d".repeat(64)
    );
    assert_eq!(
        owner(json!({"event":"retry","ticket":"A","attempt":1}))["changed"],
        true
    );
    assert_eq!(owner(claim("two"))["claim"]["attempt"], 2);
    owner(built("A", 2, "two", OTHER));
    owner(pushed("A", 2, OTHER));
    owner(
        json!({"event":"ci_batch","ticket":"A","attempt":2,"repo":REPO,"sha":OTHER,"checks":{"lint":true,"tests":true}}),
    );
    assert_eq!(
        owner(
            json!({"event":"merged","ticket":"A","attempt":2,"repo":REPO,"verified_sha":OTHER,"merge_sha":SHA,"at":2000,"evidence_sha256":"7".repeat(64)})
        )["changed"],
        true
    );
    assert_eq!(status(2000)["maintenance"]["started_at"], 2000);
    let status = |at| owner(json!({"event":"maintenance_status","ticket":"A","attempt":1,"at":at}));
    let mut stale_failure = evidence("maintenance_verification", 2100, "8");
    stale_failure["terminal_failure"] = json!(true);
    assert_eq!(owner(stale_failure)["changed"], true);
    assert_eq!(owner(claim("two"))["claim"]["spec"]["ticket"], "B");
    assert_eq!(
        status(605800)["pending"],
        json!({"effect":"record_summary","not_before":605800})
    );
    assert_eq!(
        owner(evidence("maintenance_follow_up", 605800, "f"))["changed"],
        false
    );
    assert_eq!(
        owner(evidence("maintenance_summary", 605799, "e"))["changed"],
        false
    );
    assert_eq!(
        owner(evidence("maintenance_summary", 605800, "e"))["changed"],
        true
    );
    assert_eq!(
        owner(evidence("maintenance_summary", 605801, "f"))["changed"],
        false
    );
    assert!(status(605801)["pending"].is_null());
    assert_eq!(status(605801)["maintenance"]["summary"], "e".repeat(64));
}

#[cfg(unix)]
#[test]
fn prepush_review_hold_is_private_durable_and_cannot_retry_or_release() {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::PathBuf;

    fn rows(db: &Path) -> Vec<Value> {
        let c =
            rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let mut q = c
            .prepare("SELECT request FROM pipeline_accepted ORDER BY seq")
            .unwrap();
        q.query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .map(|row| serde_json::from_str(&row.unwrap()).unwrap())
            .collect()
    }

    fn hold(root: &Path) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_molly-core"))
            .arg("pipeline-review-hold")
            .arg(root)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }
    fn make_private(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }
    fn good(output: std::process::Output) -> Value {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    let root = Cleanup(molly_verify::scratch_dir("pipeline-review-hold"));
    fs::create_dir(&root.0).unwrap();
    make_private(&root.0, 0o700);
    let db = root.0.join("pipeline.sqlite");
    let receipt = root.0.join("review-hold.json");
    let nonexistent = root.0.join("not-created.sqlite");
    let event = json!({"event":"review_hold","ticket":"A","repo":REPO,"attempt":1,"sha":SHA,
        "verifier_sha256":"2".repeat(64),"diff_sha256":"3".repeat(64),"review_sha256":"4".repeat(64)});
    assert!(
        !start(&nonexistent, event.clone(), None)
            .wait_with_output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        !nonexistent.exists(),
        "internal replay event reached DB open through ordinary stdin"
    );

    for task in [
        enter("A", "src/pkg", &[]),
        enter("C", "src/pkg/sub.rs", &[]),
        enter("D", "dependent.rs", &["A"]),
    ] {
        assert_eq!(run(&db, task, None)["changed"], true);
    }
    assert_eq!(
        run(&db, claim("local"), None)["claim"]["spec"]["ticket"],
        "A"
    );
    assert_eq!(run(&db, built("A", 1, "local", SHA), None)["changed"], true);
    make_private(&db, 0o600);
    let before = rows(&db);

    let mut packet = event.clone();
    packet.as_object_mut().unwrap().remove("event");
    packet["schema"] = json!("molly.pipeline-review-hold.v1");
    let save = |v: &Value| {
        fs::write(&receipt, serde_json::to_vec(v).unwrap()).unwrap();
        make_private(&receipt, 0o600);
    };
    for (key, wrong) in [
        ("sha", json!(OTHER)),
        ("attempt", json!(2)),
        ("repo", json!("other/project")),
    ] {
        let mut stale = packet.clone();
        stale[key] = wrong;
        let _ = save(&stale);
        let result = hold(&root.0);
        if result.status.success() {
            assert_eq!(good(result)["changed"], false);
        }
        assert_eq!(rows(&db), before);
    }
    save(&packet);
    make_private(&root.0, 0o755);
    assert!(!hold(&root.0).status.success());
    make_private(&root.0, 0o700);
    make_private(&receipt, 0o644);
    assert!(!hold(&root.0).status.success());
    make_private(&receipt, 0o600);
    let other = root.0.join("other.json");
    fs::hard_link(&receipt, &other).unwrap();
    assert!(!hold(&root.0).status.success());
    fs::remove_file(&receipt).unwrap();
    symlink(&other, &receipt).unwrap();
    assert!(!hold(&root.0).status.success());
    fs::remove_file(&receipt).unwrap();
    fs::remove_file(&other).unwrap();
    save(&packet);
    assert_eq!(rows(&db), before);
    assert_eq!(
        good(hold(&root.0))["changed"],
        true,
        "approved exact private receipt did not hold"
    );
    let held = rows(&db);
    assert_eq!(held.len(), before.len() + 1);
    assert_eq!(&held[..before.len()], before.as_slice());
    assert_eq!(held.last().unwrap()["event"], event);
    assert_eq!(good(hold(&root.0))["changed"], false);
    for incompatible in [
        pushed("A", 1, SHA),
        ci("A", 1, REPO, SHA, "tests", true),
        built("A", 1, "local", SHA),
        json!({"event":"retry","ticket":"A","attempt":1}),
        json!({"event":"triaged_retry","ticket":"A","repo":REPO,"attempt":1,"classification":"retryable",
            "failure":{"reason":"evidence_invalid"},"evidence_sha256":"5".repeat(64)}),
    ] {
        assert_eq!(run(&db, incompatible, None)["changed"], false);
    }
    assert_eq!(run(&db, claim("next"), None)["claim"], Value::Null);
    assert_eq!(rows(&db), held);
    assert_eq!(
        run(&db, enter("E", "elsewhere.rs", &[]), None)["changed"],
        true
    );
    assert_eq!(
        run(&db, claim("next"), None)["claim"]["spec"]["ticket"],
        "E"
    );
}

#[cfg(unix)]
#[test]
fn review_send_back_grants_one_fresh_attempt_and_keeps_the_hold_event() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    fn rows(db: &Path) -> Vec<Value> {
        let c =
            rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let mut q = c
            .prepare("SELECT request FROM pipeline_accepted ORDER BY seq")
            .unwrap();
        q.query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .map(|row| serde_json::from_str(&row.unwrap()).unwrap())
            .collect()
    }
    fn private(command: &str, root: &Path) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_molly-core"))
            .arg(command)
            .arg(root)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }
    fn good(output: std::process::Output) -> Value {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }
    fn save(path: &Path, event: &Value, schema: &str) {
        let mut receipt = event.clone();
        receipt.as_object_mut().unwrap().remove("event");
        receipt["schema"] = json!(schema);
        fs::write(path, serde_json::to_vec(&receipt).unwrap()).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const HOLD: &str = "molly.pipeline-review-hold.v1";
    const SEND_BACK: &str = "molly.pipeline-review-send-back.v1";
    let root = Cleanup(molly_verify::scratch_dir("pipeline-review-send-back"));
    fs::create_dir(&root.0).unwrap();
    fs::set_permissions(&root.0, fs::Permissions::from_mode(0o700)).unwrap();
    let db = root.0.join("pipeline.sqlite");
    let hold_receipt = root.0.join("review-hold.json");
    let send_back_receipt = root.0.join("review-send-back.json");
    let notes = "9".repeat(64);
    let hold = |attempt: u32, sha: &str| {
        json!({"event":"review_hold","ticket":"A","repo":REPO,"attempt":attempt,"sha":sha,
        "verifier_sha256":"2".repeat(64),"diff_sha256":"3".repeat(64),"review_sha256":"4".repeat(64)})
    };
    let send_back = |attempt: u32, sha: &str, notes: &str| {
        let mut event = hold(attempt, sha);
        event["event"] = json!("review_send_back");
        event["notes_sha256"] = json!(notes);
        event
    };

    // The ordinary stdin command refuses the event before it opens a database.
    let nonexistent = root.0.join("not-created.sqlite");
    let refused = start(&nonexistent, send_back(1, SHA, &notes), None)
        .wait_with_output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("send-back"));
    assert!(!nonexistent.exists());

    for task in [
        enter("A", "src/pkg", &[]),
        enter("C", "src/pkg/sub.rs", &[]),
    ] {
        assert_eq!(run(&db, task, None)["changed"], true);
    }
    assert_eq!(
        run(&db, claim("local"), None)["claim"]["spec"]["ticket"],
        "A"
    );
    assert_eq!(run(&db, built("A", 1, "local", SHA), None)["changed"], true);
    fs::set_permissions(&db, fs::Permissions::from_mode(0o600)).unwrap();

    // A candidate that is not held cannot be sent back.
    save(&send_back_receipt, &send_back(1, SHA, &notes), SEND_BACK);
    let before_hold = rows(&db);
    assert_eq!(
        good(private("pipeline-review-send-back", &root.0))["changed"],
        false
    );
    assert_eq!(rows(&db), before_hold);

    save(&hold_receipt, &hold(1, SHA), HOLD);
    let hold_bytes = fs::read(&hold_receipt).unwrap();
    assert_eq!(
        good(private("pipeline-review-hold", &root.0))["changed"],
        true
    );
    let held = rows(&db);
    assert_eq!(held.last().unwrap()["event"], hold(1, SHA));

    // Every field has to match the held candidate exactly.
    for (key, wrong) in [
        ("sha", json!(OTHER)),
        ("attempt", json!(2)),
        ("repo", json!("other/project")),
        ("ticket", json!("C")),
        ("verifier_sha256", json!("a".repeat(64))),
        ("diff_sha256", json!("a".repeat(64))),
        ("review_sha256", json!("a".repeat(64))),
    ] {
        let mut stale = send_back(1, SHA, &notes);
        stale[key] = wrong;
        save(&send_back_receipt, &stale, SEND_BACK);
        assert_eq!(
            good(private("pipeline-review-send-back", &root.0))["changed"],
            false,
            "{key}"
        );
        assert_eq!(rows(&db), held);
    }
    let mut malformed = send_back(1, SHA, &notes);
    malformed["notes_sha256"] = json!("not-a-digest");
    save(&send_back_receipt, &malformed, SEND_BACK);
    assert!(
        !private("pipeline-review-send-back", &root.0)
            .status
            .success()
    );
    save(&send_back_receipt, &send_back(1, SHA, &notes), HOLD);
    assert!(
        !private("pipeline-review-send-back", &root.0)
            .status
            .success()
    );
    save(&send_back_receipt, &send_back(1, SHA, &notes), SEND_BACK);
    fs::set_permissions(&send_back_receipt, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(
        !private("pipeline-review-send-back", &root.0)
            .status
            .success()
    );
    assert_eq!(rows(&db), held);

    save(&send_back_receipt, &send_back(1, SHA, &notes), SEND_BACK);
    assert_eq!(
        good(private("pipeline-review-send-back", &root.0))["changed"],
        true
    );
    let sent = rows(&db);
    assert_eq!(sent.len(), held.len() + 1);
    assert_eq!(&sent[..held.len()], held.as_slice());
    assert_eq!(sent[held.len() - 1]["event"], hold(1, SHA));
    assert_eq!(sent.last().unwrap()["event"], send_back(1, SHA, &notes));
    assert_eq!(fs::read(&hold_receipt).unwrap(), hold_bytes);

    // The same receipt and the same hold receipt change nothing a second time.
    assert_eq!(
        good(private("pipeline-review-send-back", &root.0))["changed"],
        false
    );
    assert_eq!(
        good(private("pipeline-review-hold", &root.0))["changed"],
        false
    );
    assert_eq!(rows(&db), sent);

    // The fresh attempt keeps the write reservation and carries the notes digest.
    let fresh = run(&db, claim("local"), None);
    assert_eq!(fresh["claim"]["spec"]["ticket"], "A");
    assert_eq!(fresh["claim"]["attempt"], 2);
    assert_eq!(fresh["claim"]["retry_evidence"], notes);
    assert_eq!(run(&db, claim("other"), None)["claim"], Value::Null);
    assert_eq!(
        run(&db, built("A", 2, "local", OTHER), None)["changed"],
        true
    );

    // A second hold cannot be released with the notes digest that was already used.
    save(&hold_receipt, &hold(2, OTHER), HOLD);
    assert_eq!(
        good(private("pipeline-review-hold", &root.0))["changed"],
        true
    );
    save(&send_back_receipt, &send_back(2, OTHER, &notes), SEND_BACK);
    assert_eq!(
        good(private("pipeline-review-send-back", &root.0))["changed"],
        false
    );
    save(
        &send_back_receipt,
        &send_back(2, OTHER, &"8".repeat(64)),
        SEND_BACK,
    );
    assert_eq!(
        good(private("pipeline-review-send-back", &root.0))["changed"],
        true
    );
    assert_eq!(run(&db, claim("local"), None)["claim"]["attempt"], 3);
    assert_eq!(run(&db, built("A", 3, "local", SHA), None)["changed"], true);

    // The third attempt is the last one. A held third candidate stays held.
    save(&hold_receipt, &hold(3, SHA), HOLD);
    assert_eq!(
        good(private("pipeline-review-hold", &root.0))["changed"],
        true
    );
    let last = rows(&db);
    save(
        &send_back_receipt,
        &send_back(3, SHA, &"7".repeat(64)),
        SEND_BACK,
    );
    assert_eq!(
        good(private("pipeline-review-send-back", &root.0))["changed"],
        false
    );
    assert_eq!(rows(&db), last);
    assert_eq!(run(&db, claim("local"), None)["claim"], Value::Null);
}
