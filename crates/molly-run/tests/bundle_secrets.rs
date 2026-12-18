//! The evidence bundle of a run whose task, diff or verdict holds a secret. A bundle is
//! handed to other people, so no file of it may show one.

mod recorded;

use std::collections::BTreeMap;

use molly_redaction::{Redactor, WorkspaceEnv};
use molly_run::bundle::bundle;
use molly_run::next::Conclusion;
use molly_run::plan::Plan;
use molly_verify::sha256_hex;
use serde_json::{Value, json};

type Files = BTreeMap<String, Vec<u8>>;

fn token() -> String {
    format!("ghp_{}", "a1".repeat(18))
}

/// The bundle of a recorded run after `plant` changed what it is made from. The redactor
/// knows `password` as the value of `PROBE_PASSWORD`.
fn files(password: &str, plant: impl FnOnce(&mut Plan, &mut [Value], &mut Conclusion)) -> Files {
    let environment = [("PROBE_PASSWORD".to_owned(), password.into())];
    let redactor = Redactor::new(&environment, &WorkspaceEnv::Absent);
    let mut plan = recorded::last_plan("repaired");
    let mut entries = recorded::journal("repaired");
    let mut conclusion = recorded::conclusion("repaired");
    entries.pop();
    plant(&mut plan, &mut entries, &mut conclusion);
    bundle(&plan, &entries, &conclusion, 1, 2, &redactor)
        .into_iter()
        .collect()
}

/// The result of the first verification in the recorded journal.
fn verified(entries: &mut [Value]) -> &mut Value {
    let is_result = |entry: &&mut Value| entry["phase"] == "result" && entry["command"] == "verify";
    let mut results = entries.iter_mut().filter(is_result);
    &mut results.next().expect("a verification")["result"]
}

/// `secret` is in no file, neither as it is nor as JSON writes it.
fn assert_clean(files: &Files, secret: &str) {
    let quoted = json!(secret).to_string();
    for (path, bytes) in files {
        let text = String::from_utf8_lossy(bytes);
        for form in [secret, quoted.trim_matches('"')] {
            assert!(!text.contains(form), "{form} is in {path}: {text}");
        }
    }
}

fn json_of(files: &Files, path: &str) -> Value {
    serde_json::from_slice(&files[path]).expect(path)
}

#[test]
fn a_secret_in_the_diff_is_in_no_file() {
    let secret = token();
    let files = files("", |_, entries, conclusion| {
        conclusion.diff = format!("{}+// {secret}\n", conclusion.diff);
        verified(entries)["diff"] = json!(conclusion.diff);
    });
    assert_clean(&files, &secret);
    for path in ["candidate.diff", "verify/attempt-1/candidate.diff"] {
        let diff = String::from_utf8_lossy(&files[path]);
        assert!(diff.starts_with("diff --git a/src/lib.rs"), "{diff}");
        assert!(diff.ends_with("\n+// [redacted:github_token]\n"), "{diff}");
    }
}

#[test]
fn the_digests_are_those_of_the_files_without_the_secret() {
    let files = files("", |plan, _, conclusion| {
        plan.inputs.workflow_file.extend(token().into_bytes());
        conclusion.diff = token();
    });
    assert_eq!(files["candidate.diff"], b"[redacted:github_token]");
    let expected: String = files
        .iter()
        .filter(|(path, _)| *path != "bundle.sha256")
        .map(|(path, bytes)| format!("{}  {path}\n", sha256_hex(bytes)))
        .collect();
    assert_eq!(String::from_utf8_lossy(&files["bundle.sha256"]), expected);
}

/// JSON writes a new line as `\n`, so the encoded token has a letter before it and no
/// longer looks like a token.
#[test]
fn a_token_at_the_start_of_a_second_line_is_found_in_json() {
    let secret = token();
    let text = format!("first line\n{secret}");
    let files = files("", |plan, entries, conclusion| {
        let mut task: Value = serde_json::from_slice(&plan.inputs.task_file).expect("task");
        task["description"] = json!(text);
        plan.inputs.task_file = task.to_string().into_bytes();
        conclusion.verdict["blockers"] = json!([text]);
        verified(entries)["verdict"]["blockers"] = json!([text]);
    });
    assert_clean(&files, &secret);
    let cleaned = "first line\n[redacted:github_token]";
    assert_eq!(json_of(&files, "task.json")["description"], cleaned);
    for path in ["verdict.json", "verify/attempt-1/verdict.json"] {
        assert_eq!(json_of(&files, path)["blockers"], json!([cleaned]));
    }
    let events = String::from_utf8_lossy(&files["events.jsonl"]);
    assert!(events.contains("[redacted:github_token]"), "{events}");
}

/// JSON writes a quote, a backslash and a line end in another way than the environment.
#[test]
fn a_secret_that_json_has_to_escape_is_found() {
    let secret = "qu\"ote\\back\nslash-é-value";
    let files = files(secret, |plan, entries, conclusion| {
        let task = json!({"title": secret, "note": "kept"});
        plan.inputs.task_file = task.to_string().into_bytes();
        plan.pack[0].reason = secret.to_owned();
        conclusion.verdict["blockers"] = json!([secret]);
        verified(entries)["verdict"]["blockers"] = json!([secret]);
    });
    assert_clean(&files, secret);
    let marker = "[redacted:PROBE_PASSWORD]";
    let task = json_of(&files, "task.json");
    assert_eq!(task, json!({"title": marker, "note": "kept"}));
    assert_eq!(json_of(&files, "pack.json")["items"][0]["reason"], marker);
    assert_eq!(json_of(&files, "verdict.json")["blockers"], json!([marker]));
}

#[test]
fn a_secret_as_an_object_key_is_found() {
    let secret = token();
    let files = files("", |plan, _, conclusion| {
        let map = json!({&secret: 1});
        plan.inputs.task_file = map.to_string().into_bytes();
        conclusion.verdict["checks"] = map;
    });
    assert_clean(&files, &secret);
    let cleaned = json!({"[redacted:github_token]": 1});
    assert_eq!(json_of(&files, "task.json"), cleaned);
    assert_eq!(json_of(&files, "verdict.json")["checks"], cleaned);
}

#[test]
fn a_file_that_is_not_json_is_cleaned_as_text() {
    let secret = token();
    let files = files("", |plan, _, _| {
        plan.inputs.task_file = format!("{{\"title\": {secret}").into_bytes();
        plan.inputs.workflow_file = format!("# {secret}\nversion: 1\n").into_bytes();
    });
    assert_eq!(
        files["task.json"],
        b"{\"title\": [redacted:github_token]".as_slice()
    );
    assert_eq!(
        files["workflow.yaml"],
        b"# [redacted:github_token]\nversion: 1\n"
    );
}

/// A task is the file of the person who wrote it. Only a secret changes its bytes.
#[test]
fn a_task_without_a_secret_keeps_its_bytes() {
    let task = b"{ \"title\" :\"a\",\n\n\"list\":[1 ,2] }  \n".to_vec();
    let files = files("another-password", |plan, _, _| {
        plan.inputs.task_file.clone_from(&task);
    });
    assert_eq!(files["task.json"], task);
}

/// Reading a task keeps the last of two equal keys, so the first one is only in the bytes.
#[test]
fn a_secret_under_a_key_that_is_there_twice_is_found() {
    let secret = token();
    let files = files("", |plan, _, _| {
        plan.inputs.task_file =
            format!("{{\"title\": \"{secret}\", \"title\": \"b\"}}").into_bytes();
    });
    assert_clean(&files, &secret);
    assert_eq!(json_of(&files, "task.json"), json!({"title": "b"}));
}
