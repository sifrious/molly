//! A tracker comment leaves this machine, so its text shows no secret. It names the digest
//! of a verdict in the evidence bundle, and that is the digest of the file as it is there.
//! A status change carries no text from the journal, and what a process knows about
//! secrets does not change which status changes are pending.

mod recorded;

use molly_redaction::{Redactor, WorkspaceEnv};
use molly_run::bundle::bundle;
use molly_run::tracker::{Target, Update, has_pending, transitions, unposted, updates};
use molly_verify::sha256_hex;
use serde_json::{Value, json};

fn token() -> String {
    format!("ghp_{}", "a1".repeat(18))
}

fn redactor() -> Redactor {
    Redactor::new(&[], &WorkspaceEnv::Absent)
}

/// The journal of a run with two verdicts, the first one changed by `plant`.
fn journal(plant: impl FnOnce(&mut Value)) -> Vec<Value> {
    let mut entries = recorded::journal("repaired");
    let is_result = |entry: &&mut Value| entry["phase"] == "result" && entry["command"] == "verify";
    let first = entries.iter_mut().find(is_result).expect("a verification");
    plant(&mut first["result"]["verdict"]);
    entries
}

fn verdicts(entries: &[Value]) -> Vec<Update> {
    let mut found = updates("repaired", entries, &redactor());
    found.retain(|update| update.kind == "verdict");
    assert_eq!(found.len(), 2);
    found
}

/// Each comment about a verdict has the digest of that verdict's file in the bundle.
fn assert_digests_of_the_files(entries: &[Value]) {
    let plan = recorded::last_plan("repaired");
    let conclusion = recorded::conclusion("repaired");
    let files = bundle(&plan, entries, &conclusion, 1, 2, &redactor());
    for (index, update) in verdicts(entries).iter().enumerate() {
        let name = format!("verify/attempt-{}/verdict.json", index + 1);
        let (_, bytes) = files.iter().find(|(path, _)| *path == name).expect(&name);
        let line = format!("- verdict sha256: `{}`\n", sha256_hex(bytes));
        assert!(update.body.contains(&line), "{line} {}", update.body);
    }
}

#[test]
fn the_digest_of_a_verdict_is_the_digest_of_its_file() {
    assert_digests_of_the_files(&journal(|_| {}));
}

#[test]
fn the_digest_of_a_verdict_with_a_secret_is_the_digest_of_its_file() {
    assert_digests_of_the_files(&journal(|verdict| {
        verdict["blockers"] = json!([format!("first line\n{}", token())]);
    }));
}

#[test]
fn a_comment_shows_no_secret() {
    let entries = journal(|verdict| {
        let detail = json!({"protected_tests_confirmed": ["t_one", token()]});
        verdict["checks"] = json!([{"check": "commands", "detail": detail}]);
    });
    let body = &verdicts(&entries)[0].body;
    assert!(!body.contains(&token()), "{body}");
    assert!(
        body.ends_with("- protected tests confirmed: t_one, [redacted:github_token]"),
        "{body}"
    );
}

#[test]
fn a_comment_about_a_verdict_without_a_confirmed_test_says_none() {
    let none = json!({"check": "commands", "detail": {"protected_tests_confirmed": []}});
    for checks in [json!([]), json!([none])] {
        let entries = journal(|verdict| verdict["checks"] = checks);
        let body = &verdicts(&entries)[0].body;
        assert!(
            body.ends_with("- protected tests confirmed: none"),
            "{body}"
        );
    }
}

/// The subject says what is posted already. A secret that only one process knows must not
/// change it, or the next process posts the same thing again.
#[test]
fn the_subject_is_the_same_whatever_the_process_knows() {
    let entries = journal(|_| {});
    let subjects = |redactor: &Redactor| -> Vec<String> {
        unposted("repaired-1", &entries, redactor)
            .into_iter()
            .map(|update| update.subject)
            .collect()
    };
    let expected = subjects(&redactor());
    for secret in ["repaired-1", expected.last().expect("a subject")] {
        let environment = [("PROBE_TOKEN".to_owned(), secret.as_bytes().to_vec())];
        let knows = Redactor::new(&environment, &WorkspaceEnv::Absent);
        assert_eq!(subjects(&knows), expected, "{secret}");
    }
}

/// The recorded runs ask for the status changes their conclusions call for: every run that
/// started asks for In Progress, and only a verified PASS asks for In Review.
#[test]
fn recorded_runs_ask_for_in_review_only_when_they_pass() {
    for (run, expected) in [
        ("passed", &[Target::InProgress, Target::InReview][..]),
        ("repaired", &[Target::InProgress, Target::InReview]),
        ("tracked", &[Target::InProgress, Target::InReview]),
        ("out-of-attempts", &[Target::InProgress]),
        ("no-code", &[Target::InProgress]),
        ("unavailable", &[Target::InProgress]),
    ] {
        let targets: Vec<Target> = transitions(run, &recorded::journal(run))
            .into_iter()
            .map(|transition| transition.target)
            .collect();
        assert_eq!(targets, expected, "{run}");
    }
}

/// A replay takes the lease while a comment or a status change is pending, whatever secrets
/// the replaying process knows, and stops taking it once both are recorded.
#[test]
fn pending_work_is_the_same_whatever_the_process_knows() {
    let entries = journal(|_| {});
    let knowing = |secret: &str| {
        let environment = [("PROBE_TOKEN".to_owned(), secret.as_bytes().to_vec())];
        Redactor::new(&environment, &WorkspaceEnv::Absent)
    };
    let redactors = [redactor(), knowing("repaired"), knowing("started")];

    let mut commented = entries.clone();
    for update in unposted("repaired", &entries, &redactor()) {
        commented.push(json!({"phase": "tracker", "subject": update.subject}));
    }
    let mut settled = commented.clone();
    for transition in transitions("repaired", &entries) {
        settled.push(
            json!({"phase": "tracker_status", "subject": transition.subject, "outcome": "applied"}),
        );
    }
    for redactor in &redactors {
        assert!(has_pending("repaired", &entries, redactor));
        assert!(
            has_pending("repaired", &commented, redactor),
            "status changes are pending"
        );
        assert!(!has_pending("repaired", &settled, redactor));
    }
}
