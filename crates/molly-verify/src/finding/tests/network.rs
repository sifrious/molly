//! A command whose tests the sandbox kept from the network says nothing about the candidate
//! (MME-9523). `network_denied` is in its record only when it ran in the sandbox and did not exit
//! 0 (`crate::network`).

use super::*;

const PEST: &str = "vendor/bin/pest tests/Feature/StoreTest.php";
const LINE: &str = "SQLSTATE[08006] [7] connection to server at \"127.0.0.1\", port 5432 failed: Operation not permitted";

/// The record of a Pest run that exited 2 after the sandbox denied it PostgreSQL.
fn denied(exit: Option<i64>) -> Value {
    let mut record = ended(exit, &format!("  {LINE}\n"));
    record["network_denied"] = json!(LINE);
    record
}

/// A report with one case of each class, and what became of it.
fn report(cases: &[(&str, Option<&str>)]) -> Result<Vec<Case>, String> {
    Ok(cases
        .iter()
        .map(|(class, problem)| Case {
            class: (*class).to_owned(),
            name: "it stores".to_owned(),
            problem: problem.map(str::to_owned),
            ..Case::default()
        })
        .collect())
}

fn blocker(exit: &str) -> String {
    format!(
        "infrastructure_unavailable: {PEST} could not connect because the macOS sandbox denies the network (exit {exit}; {LINE})"
    )
}

/// An error in the report, a report that nobody can read, and a command without a report.
#[test]
fn a_command_that_the_sandbox_kept_off_the_network_is_not_run() {
    let numbers = classes(&[("A", 1), ("B", 1)]);
    for expected in [
        Expected::Cases(&numbers, report(&[("A", Some("error")), ("B", None)])),
        Expected::Cases(&numbers, Err("it is empty".to_owned())),
        Expected::Files(Ok(BTreeMap::new())),
        Expected::Unreadable,
    ] {
        let finding = classify(&command(PEST), &denied(Some(2)), b"", &expected);
        assert_eq!(finding, Finding::Unavailable(blocker("2")));
        assert_eq!(decide(&[finding]), (Outcome::NotRun, vec![blocker("2")]));
    }
}

/// The same command, when an assertion failed as well: that one the candidate can fix.
#[test]
fn an_assertion_that_failed_in_the_report_keeps_the_failure() {
    let numbers = classes(&[("A", 1), ("B", 1)]);
    let both = report(&[("A", Some("error")), ("B", Some("failure"))]);
    assert_eq!(
        classify(
            &command(PEST),
            &denied(Some(2)),
            b"",
            &Expected::Cases(&numbers, both)
        ),
        Finding::Blocked(format!(
            "command_failed: {PEST} (exit 2); failing tests: A: it stores (error), B: it stores (failure)"
        ))
    );
}

/// What stopped a command is named first, and a command that exited 0 is judged by its tests.
#[test]
fn a_stopped_command_and_one_that_exited_0_keep_their_verdict() {
    let mut timed_out = denied(None);
    timed_out["timed_out"] = json!(true);
    let mut escaped = denied(Some(2));
    escaped["escaped_group"] = json!(true);
    let mut limited = denied(Some(152));
    limited["resource_limit_exceeded"] =
        json!({"limit": "cpu_seconds_per_process", "maximum": 1, "observed": 1, "unit": "seconds"});
    let mut left = denied(Some(2));
    left["sweep"] = json!({"left_running": 1});
    for (record, says) in [
        (timed_out, format!("timeout: {PEST}")),
        (
            escaped,
            format!(
                "process_escaped_group: {PEST} (output was still held open after the group was killed)"
            ),
        ),
        (
            limited,
            format!(
                "resource_limit_exceeded: {PEST} exceeded cpu_seconds_per_process (maximum 1 seconds, observed 1 seconds)"
            ),
        ),
        (
            left,
            format!(
                "process_escaped_sandbox: {PEST} (1 process of its sandbox still running after the sweep)"
            ),
        ),
    ] {
        assert_eq!(
            classify(&command(PEST), &record, b"", &Expected::Unreadable),
            Finding::Blocked(says)
        );
    }

    let numbers = classes(&[("A", 1)]);
    assert_eq!(
        classify(
            &command(PEST),
            &denied(Some(0)),
            b"",
            &Expected::Cases(&numbers, report(&[("A", None)]))
        ),
        Finding::Confirmed
    );
}
