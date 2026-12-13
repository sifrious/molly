//! A run writes what was recorded in `molly-run/fixtures/recorded`. A run that another
//! process finishes ends as if nothing had happened, wherever the first process was when
//! it died. And a process that lost its lease writes nothing.
//!
//! What comes next is decided from the journal alone (`molly_run::next`), and the unit
//! tests prove that for every part of a recorded journal. These tests do the same with
//! the real binary, its files, its verifier and its lease.

mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use molly_verify::sha256_hex;
use serde_json::Value;
use support::{FIXED, FakeOllama, Reply, Run, WRONG, fake_ollama, kill_9, wait_until};

const WORSE: &str = "```rust\n/// Returns the sum of `a` and `b`.\npub fn add(a: i64, b: i64) -> i64 {\n    a / b\n}\n\n/// Returns `a` minus `b`.\npub fn sub(a: i64, b: i64) -> i64 {\n    a - b\n}\n```\n";
const TALK: &str = "I fixed it, trust me.";

/// What differs between two runs with the same replies: the process, times, cargo's output
/// with its times, and the digests that follow from them. A repair prompt holds cargo's
/// output, so its digest is one of those.
const VARIES: [&str; 12] = [
    "pid",
    "at_ms",
    "request_ms",
    "wall_ms",
    "duration_ms",
    "stdout_tail",
    "stderr_tail",
    "stdout_sha256",
    "stderr_sha256",
    "prompt_sha256",
    "prev_sha256",
    "result_sha256",
];

fn steady(value: &mut Value) {
    if let Some(object) = value.as_object_mut() {
        for name in VARIES {
            object.remove(name);
        }
        object.values_mut().for_each(steady);
    } else if let Some(list) = value.as_array_mut() {
        list.iter_mut().for_each(steady);
    }
}

/// A run whose base commit has a fixed date, so every such run has the same base.
fn new_run(run_id: &'static str, model: &FakeOllama) -> Run {
    let mut run = Run::new(run_id, &model.url);
    for name in ["GIT_AUTHOR_DATE", "GIT_COMMITTER_DATE"] {
        run.env
            .push((name.to_owned(), "2026-12-12T12:00:00Z".to_owned()));
    }
    run
}

fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut open = vec![dir.to_owned()];
    while let Some(next) = open.pop() {
        for entry in std::fs::read_dir(&next).expect("evidence").flatten() {
            let path = entry.path();
            if path.is_dir() {
                open.push(path);
            } else {
                let name = path.strip_prefix(dir).expect("inside").to_string_lossy();
                found.insert(name.into_owned(), std::fs::read(&path).expect("file"));
            }
        }
    }
    found
}

/// What the evidence says about the work, for comparing two runs. A restart shows in
/// `accounting.json`, `events.jsonl`, `run-state.json` and the lost requests, and the
/// digests follow from the times, so those are left out.
fn evidence(bundle: &Path) -> BTreeMap<String, String> {
    let files = files(bundle);
    let manifest = String::from_utf8(files["bundle.sha256"].clone()).expect("utf-8");
    let expected: String = files
        .iter()
        .filter(|(name, _)| *name != "bundle.sha256")
        .map(|(name, bytes)| format!("{}  {name}\n", sha256_hex(bytes)))
        .collect();
    assert_eq!(manifest, expected, "every file is in the list of digests");

    let mut facts = BTreeMap::new();
    for (name, bytes) in files {
        let text = String::from_utf8(bytes).expect("utf-8");
        let text = match name.as_str() {
            "bundle.sha256" | "accounting.json" | "events.jsonl" | "run-state.json" => {
                String::new()
            }
            "model-requests.jsonl" => {
                let mut kept = String::new();
                for line in text.lines() {
                    let mut request: Value = serde_json::from_str(line).expect("json line");
                    steady(&mut request);
                    if request["outcome"] != "interrupted" {
                        kept.push_str(&format!("{request}\n"));
                    }
                }
                kept
            }
            _ if name.ends_with("verdict.json") => {
                let mut verdict: Value = serde_json::from_str(&text).expect("json");
                steady(&mut verdict);
                verdict.to_string()
            }
            _ => text,
        };
        facts.insert(name, text);
    }
    facts
}

fn bundle(run: &Run) -> PathBuf {
    run.root.join("evidence").join(run.run_id)
}

fn assert_same_evidence(label: &str, actual: &Path, expected: &Path) {
    let (actual, expected) = (evidence(actual), evidence(expected));
    assert!(
        actual.keys().eq(expected.keys()),
        "{label}: {:?} and not {:?}",
        actual.keys(),
        expected.keys()
    );
    for (name, text) in &expected {
        assert_eq!(&actual[name], text, "{label}, {name}");
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to.parent().expect("parent")).expect("mkdir");
    let status = Command::new("cp").arg("-R").args([from, to]).status();
    assert!(status.expect("cp").success());
}

/// The run as it was when its journal had only these lines and its process was killed.
fn killed_after(lines: &[&str], whole: &Run, model: &FakeOllama) -> Run {
    let run = new_run(whole.run_id, model);
    copy(&whole.state(), &run.state());
    std::fs::write(
        run.state().join("journal.jsonl"),
        lines
            .iter()
            .map(|line| format!("{line}\n"))
            .collect::<String>(),
    )
    .expect("journal");
    let path = run.state().join("lease.json");
    let mut lease: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("lease.json")).expect("json");
    lease["released"] = Value::Bool(false);
    std::fs::write(&path, lease.to_string()).expect("lease.json");
    run.expire_lease();
    run
}

#[test]
fn a_run_writes_what_was_recorded() {
    for (name, script) in [
        ("repaired", vec![WRONG, FIXED]),
        ("no-code", vec![TALK]),
        ("no-progress", vec![WRONG]),
        ("out-of-attempts", vec![WRONG, TALK, WORSE]),
    ] {
        let replies = script.into_iter().map(Reply::Answer).collect();
        let run = new_run(name, &fake_ollama(replies));
        run.once();
        let recorded = support::fixtures().join("../recorded").join(name);
        let text = std::fs::read_to_string(recorded.join("journal.jsonl")).expect("recorded");
        let expected: Vec<Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).expect("json line"))
            .collect();
        let actual = run.journal();
        assert_eq!(actual.len(), expected.len(), "{name}, entries");
        for (mut actual, mut expected) in actual.into_iter().zip(expected) {
            steady(&mut actual);
            steady(&mut expected);
            assert_eq!(actual.to_string(), expected.to_string(), "{name}");
        }
        assert_same_evidence(name, &bundle(&run), &recorded.join("evidence"));
    }
}

#[test]
fn a_run_that_dies_after_any_entry_ends_the_same() {
    let replies = [Reply::Answer(WRONG), Reply::Answer(FIXED)];
    let whole = new_run("dies-anywhere", &fake_ollama(replies.to_vec()));
    let (code, summary) = whole.once();
    assert_eq!(code, 0, "{summary}");
    let text = std::fs::read_to_string(whole.state().join("journal.jsonl")).expect("journal");
    let lines: Vec<&str> = text.lines().collect();
    let entries = whole.journal();
    assert_eq!(entries.len(), 14);

    let of_a_request = |phase: &str, until: usize| {
        entries[..until]
            .iter()
            .filter(|entry| entry["phase"] == phase && entry["command"] == "model_request")
            .count()
    };
    for kept in 1..lines.len() {
        let label = format!("killed after {}", lines[kept - 1]);
        let answered = of_a_request("result", kept);
        let lost = of_a_request("intent", kept) - answered;
        let model = fake_ollama(replies[answered.min(1)..].to_vec());
        let run = killed_after(&lines[..kept], &whole, &model);

        let (code, resumed) = run.once();
        assert_eq!(code, 0, "{label}: {resumed}");
        assert_eq!(resumed["verdict"], "PASS", "{label}");
        assert_eq!(resumed["attempts"], 2, "{label}");
        assert_eq!(resumed["epoch"], 2, "{label}");
        assert_eq!(resumed["model_requests"], 2 + lost, "{label}");
        assert_eq!(
            model.hits(),
            2 - answered,
            "{label}: nothing is asked twice"
        );
        assert_same_evidence(&label, &bundle(&run), &bundle(&whole));
        let _ = std::fs::remove_dir_all(&run.root);
    }
}

#[test]
fn a_run_killed_while_it_writes_the_evidence_ends_the_same() {
    let replies = [Reply::Hang, Reply::Answer(FIXED)];
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let whole = new_run("dies-writing", &model);
    assert_eq!(whole.once().0, 0);

    let model = fake_ollama(replies.to_vec());
    let run = new_run("dies-writing", &model);
    let mut first = run.spawn();
    wait_until("the first request", || model.hits() >= 1);
    kill_9(&mut first);
    run.expire_lease();

    // Opening a pipe for writing waits for a reader, so the second process stops in the
    // middle of the bundle, with the files before this one written.
    let bundle_dir = bundle(&run);
    std::fs::create_dir_all(&bundle_dir).expect("evidence");
    let pipe = bundle_dir.join("events.jsonl");
    let made = Command::new("mkfifo").arg(&pipe).status();
    assert!(made.expect("mkfifo").success());
    let mut second = run.spawn();
    wait_until("the file before the pipe", || {
        std::fs::read(bundle_dir.join("accounting.json")).is_ok_and(|bytes| bytes.ends_with(b"}"))
    });
    kill_9(&mut second);
    run.expire_lease();
    assert!(!bundle_dir.join("bundle.sha256").exists());
    let last = run.journal().pop().expect("entry");
    assert_eq!(
        (&last["phase"], &last["command"]),
        (&Value::from("intent"), &Value::from("conclude")),
        "the journal does not say concluded before the evidence is complete"
    );
    std::fs::remove_file(&pipe).expect("remove the pipe");

    let (code, resumed) = run.once();
    assert_eq!(code, 0, "{resumed}");
    assert_eq!(resumed["epoch"], 3);
    assert_eq!(resumed["attempts"], 1);
    assert_eq!(model.hits(), 2, "the lost request and its repetition");
    assert_same_evidence("killed while writing", &bundle(&run), &bundle(&whole));
}

/// Pause a process, as the machine going to sleep would, or let it go on.
fn signal(process: &std::process::Child, name: &str) {
    let status = Command::new("kill")
        .args([name, &process.id().to_string()])
        .status();
    assert!(status.expect("kill").success(), "{name}");
}

/// Let another process take over the run of the paused `first` and finish it. Then wake
/// `first` with `wake`: it has to end with exit code 4 and change nothing.
fn loses_its_lease(run: &Run, mut first: std::process::Child, wake: impl FnOnce()) {
    signal(&first, "-STOP");
    run.expire_lease();
    let (code, summary) = run.once();
    assert_eq!(summary["epoch"], 2, "{code}: {summary}");
    let journal = std::fs::read(run.state().join("journal.jsonl")).expect("journal");
    let evidence = files(&bundle(run));

    signal(&first, "-CONT");
    wake();
    assert_eq!(first.wait().expect("wait").code(), Some(4));
    assert_eq!(
        std::fs::read(run.state().join("journal.jsonl")).expect("journal"),
        journal,
        "the process that lost its lease wrote to the journal"
    );
    assert_eq!(
        files(&bundle(run)),
        evidence,
        "the process that lost its lease wrote to the evidence"
    );
}

#[test]
fn a_process_that_loses_its_lease_during_a_request_records_nothing() {
    let model = fake_ollama(vec![Reply::Held(WRONG), Reply::Answer(FIXED)]);
    let run = new_run("lost-asking", &model);
    let first = run.spawn();
    wait_until("the first request", || model.hits() >= 1);
    loses_its_lease(&run, first, || model.release());
}

#[test]
fn a_process_that_loses_its_lease_during_a_verification_records_nothing() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let mut run = new_run("lost-verifying", &model);
    let (begun, go) = (run.root.join("begun"), run.root.join("go"));
    run.task = slow_to_verify(&run.root, &begun, &go);
    let first = run.spawn();
    wait_until("the verification", || begun.is_dir());
    loses_its_lease(&run, first, || std::fs::write(go, "").expect("go"));
}

/// Loading the model writes nothing before it, so the journal cannot refuse it. The look at
/// the lease before each action does.
#[test]
fn a_process_that_lost_its_lease_does_not_load_the_model() {
    let whole = new_run("lost-loading", &fake_ollama(vec![Reply::Answer(FIXED)]));
    assert_eq!(whole.once().0, 0);
    let text = std::fs::read_to_string(whole.state().join("journal.jsonl")).expect("journal");
    let frozen: Vec<&str> = text.lines().take(3).collect();
    assert!(frozen[2].contains("base_frozen"), "{}", frozen[2]);
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = killed_after(&frozen, &whole, &model);

    // Git runs this hook when the process checks out its copy of the base. That is after
    // it took the lease and right before its first action.
    let hooks = run.root.join("hooks");
    let lease = run.state().join("lease.json");
    let mut foreign: Value =
        serde_json::from_slice(&std::fs::read(&lease).expect("lease.json")).expect("json");
    foreign["token"] = Value::from("somebody else");
    foreign["epoch"] = Value::from(9);
    std::fs::create_dir_all(&hooks).expect("hooks");
    std::fs::write(hooks.join("foreign.json"), foreign.to_string()).expect("foreign.json");
    let hook = hooks.join("post-checkout");
    let script = format!(
        "#!/bin/sh\ncp '{}' '{}'\n",
        hooks.join("foreign.json").display(),
        lease.display()
    );
    std::fs::write(&hook, script).expect("hook");
    for command in [
        Command::new("chmod").arg("+x").arg(&hook),
        Command::new("git")
            .arg("-C")
            .arg(run.state().join("work/trusted-e1"))
            .args(["config", "core.hooksPath"])
            .arg(&hooks),
    ] {
        assert!(command.status().expect("command").success());
    }

    let (code, output) = run.once();
    assert_eq!(code, 4, "{output}");
    assert!(output.to_string().contains("foreign_lease"), "{output}");
    assert_eq!((model.warmups(), model.hits()), (0, 0));
    assert_eq!(run.journal().len(), 4, "the lease, and nothing after it");
}

/// A run of its own copy of the fixture, so a test can change the files.
fn with_own_files(mut run: Run) -> Run {
    copy(&support::fixtures(), &run.root.join("m1"));
    run.task = run.root.join("m1/task.json");
    run
}

/// Somebody edits a file that the prompt shows, and the frozen copy of the base is gone. So
/// the next process freezes the base again and sends another prompt.
fn change_the_base(run: &Run) {
    std::fs::remove_dir_all(run.state().join("work/trusted-e1")).expect("the frozen base");
    let path = run.task.with_file_name("calc/src/lib.rs");
    let source = std::fs::read_to_string(&path).expect("lib.rs");
    std::fs::write(&path, format!("//! Changed.\n{source}")).expect("lib.rs");
}

/// The first process verified its code and died. The next one gets other code for its other
/// prompt.
#[test]
fn a_verdict_about_older_code_does_not_end_the_run() {
    let whole = new_run("other-code", &fake_ollama(vec![Reply::Answer(FIXED)]));
    let whole = with_own_files(whole);
    assert_eq!(whole.once().0, 0);
    let text = std::fs::read_to_string(whole.state().join("journal.jsonl")).expect("journal");
    let verified: Vec<&str> = text.lines().take(8).collect();
    assert!(verified[7].contains(r#""outcome":"PASS""#));

    let model = fake_ollama(vec![Reply::Answer(WRONG)]);
    let mut run = killed_after(&verified, &whole, &model);
    run.task = whole.task.clone();
    change_the_base(&run);

    let (code, summary) = run.once();
    assert_eq!((code, &summary["verdict"]), (1, &Value::from("FAIL")));
    let requests = std::fs::read_to_string(bundle(&run).join("model-requests.jsonl"));
    let verdicts: Vec<Value> = requests
        .expect("requests")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("json line")["verdict"].clone())
        .collect();
    assert_eq!(verdicts, ["PASS", "FAIL", "FAIL"], "each has its own");
}

#[test]
fn a_lost_request_is_counted_when_the_next_process_has_another_prompt() {
    let model = fake_ollama(vec![Reply::Hang, Reply::Answer(FIXED)]);
    let run = with_own_files(new_run("other-prompt", &model));
    let mut first = run.spawn();
    wait_until("the first request", || model.hits() >= 1);
    kill_9(&mut first);
    run.expire_lease();
    change_the_base(&run);

    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["attempts"], 1);
    assert_eq!(summary["model_requests"], 2, "the lost one and the new one");
    let accounting = std::fs::read(bundle(&run).join("accounting.json")).expect("accounting");
    let accounting: Value = serde_json::from_slice(&accounting).expect("json");
    assert_eq!(accounting["totals"]["interrupted_requests"], 1);
    let requests = &accounting["attempts"];
    assert_eq!(requests[0]["outcome"], "interrupted");
    assert_eq!(requests[1]["verdict"], "PASS");
    assert_ne!(requests[0]["prompt_sha256"], requests[1]["prompt_sha256"]);
}

/// The fixture task with a test command that waits for the file `go` when it is the first
/// to run. The second process is not held up.
fn slow_to_verify(root: &Path, begun: &Path, go: &Path) -> PathBuf {
    let path = root.join("m1/task.json");
    copy(&support::fixtures(), &root.join("m1"));
    let mut task: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("task.json")).expect("json");
    let script = format!(
        "if mkdir '{}' 2>/dev/null; then while [ ! -f '{}' ]; do sleep 0.02; done; fi",
        begun.display(),
        go.display()
    );
    task["verification"] = serde_json::json!([{"cmd": ["sh", "-c", script], "timeout_s": 60}]);
    std::fs::write(&path, task.to_string()).expect("task.json");
    path
}
