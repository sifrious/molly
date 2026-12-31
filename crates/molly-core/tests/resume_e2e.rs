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

use molly_verify::{ALLOW_UNISOLATED, git, sha256_hex};
use serde_json::Value;
use support::files::{asking_for_whole_files, change_the_base, copy, opted_out, with_own_files};
use support::{
    FIXED, FIXED_WHOLE, FakeOllama, Reply, Run, WRONG, WRONG_WHOLE, fake_ollama, kill_9, wait_until,
};

/// A third whole file that fails, for the recorded run that uses all its attempts.
const WORSE: &str = "```rust\n/// Returns the sum of `a` and `b`.\npub fn add(a: i64, b: i64) -> i64 {\n    a / b\n}\n\n/// Returns `a` minus `b`.\npub fn sub(a: i64, b: i64) -> i64 {\n    a - b\n}\n```\n";
const TALK: &str = "I fixed it, trust me.";

/// What differs between two runs with the same replies: the process, times, cargo's output
/// with its times, and the digests that follow from them. A repair prompt holds cargo's
/// output, so its digest is one of those.
const VARIES: [&str; 13] = [
    "pid",
    "program_sha256",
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

/// What accounting schema 2 (MME-9587) added to the journal: the `request` that an intent and a
/// warm-up measured, Ollama's other counters in a reply and a warm-up, and the `accounting` of the
/// conclusion. The recorded runs are older.
const JOURNAL_SCHEMA_2: [&str; 8] = [
    "request",
    "prompt_tokens_evaluated",
    "prompt_tokens_cached",
    "load_duration_ns",
    "prompt_eval_duration_ns",
    "eval_duration_ns",
    "done_reason",
    "accounting",
];

/// What accounting schema 2 added to each line of `model-requests.jsonl`. The recorded runs
/// journaled none of it, and `request_id` and `epoch` name the process that sent the request,
/// which depends on where the first process died.
const REQUEST_SCHEMA_2: [&str; 22] = [
    "request_id",
    "epoch",
    "request_category",
    "provider",
    "prompt_bytes",
    "prompt_chars",
    "logical_input_tokens",
    "logical_input_tokens_kind",
    "tokenizer",
    "prompt_tokens_evaluated",
    "prompt_tokens_cached",
    "prompt_cache_status",
    "load_duration_ns",
    "prompt_eval_duration_ns",
    "eval_duration_ns",
    "done_reason",
    "billed_cost_usd",
    "billed_cost_status",
    "provider_version",
    "prompt_eval_count_semantics",
    "prompt_input_tokens",
    "prompt_tokens_uncached",
];

/// A journal entry as accounting schema 1 wrote it. A warm-up had no token counters then.
fn as_schema_1(entry: &mut Value) {
    let warmup = entry["phase"] == "warmup";
    let strip = |object: &mut serde_json::Map<String, Value>| {
        for name in JOURNAL_SCHEMA_2 {
            object.shift_remove(name);
        }
        if warmup {
            object.shift_remove("completion_tokens");
            object.shift_remove("total_duration_ns");
        }
    };
    if let Some(result) = entry.get_mut("result").and_then(Value::as_object_mut) {
        strip(result);
    }
    if let Some(object) = entry.as_object_mut() {
        strip(object);
    }
}

fn steady(value: &mut Value) {
    if let Some(object) = value.as_object_mut() {
        for name in VARIES {
            // `remove` would move the last field into the gap.
            object.shift_remove(name);
        }
        // The recorded runs are older than the list of files in a PASS, and than the isolation
        // of a verdict.
        if object.contains_key("protected_tests_confirmed") {
            object.shift_remove("files");
        }
        if object.contains_key("verifier") {
            object.shift_remove("isolation");
            // And than the line that says what a PASS means.
            if let Some(Value::Array(lines)) = object.get_mut("uncertainty") {
                lines.retain(|line| {
                    !line
                        .as_str()
                        .is_some_and(|line| line.starts_with("pass_means:"))
                });
            }
        }
        // They are older than `task_key` too, and its repository is a path of this machine.
        // They are older than `knowledge`, which records that no knowledge store was found and
        // the run retrieved lexically, as the recorded runs did.
        if object.get("phase").and_then(Value::as_str) == Some("started") {
            object.shift_remove("task_key");
            object.shift_remove("knowledge");
        }
        object.values_mut().for_each(steady);
    } else if let Some(list) = value.as_array_mut() {
        list.iter_mut().for_each(steady);
    }
}

/// The same run, with the commands of the verifier outside the sandbox of macOS: as the recorded
/// runs were made, or for a command that talks to the test through files outside the scratch
/// directory. The sandbox denies those, and the other tests here run in it.
fn unsandboxed(mut run: Run) -> Run {
    run.env.push((ALLOW_UNISOLATED.to_owned(), "1".to_owned()));
    run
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
                    if let Some(object) = request.as_object_mut() {
                        for name in REQUEST_SCHEMA_2 {
                            object.shift_remove(name);
                        }
                    }
                    if request["outcome"] != "interrupted" {
                        kept.push_str(&format!("{request}\n"));
                    }
                }
                kept
            }
            // The recorded runs are older than the reason that a protected test file has now.
            "pack.json" => text.replace(
                "protected test that references `add`",
                "protected test file",
            ),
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

/// The recorded runs asked for whole files and got them, before exact edits were the default.
/// So the task of each run here says `"bounded_edit": false`, and the run has to write what was
/// recorded, with two differences that follow from that key: the digest and the copy of the
/// task file. Both are checked against the task file with the key.
#[test]
fn a_run_writes_what_was_recorded() {
    let recorded_task = std::fs::read_to_string(support::fixtures().join("task.json"));
    let recorded_task = recorded_task.expect("task.json");
    let task = opted_out(&recorded_task);
    for (name, script) in [
        ("repaired", vec![WRONG_WHOLE, FIXED_WHOLE]),
        ("no-code", vec![TALK]),
        ("no-progress", vec![WRONG_WHOLE]),
        ("out-of-attempts", vec![WRONG_WHOLE, TALK, WORSE]),
    ] {
        let replies = script.into_iter().map(Reply::Answer).collect();
        let run = unsandboxed(asking_for_whole_files(new_run(name, &fake_ollama(replies))));
        run.once();
        assert_eq!(std::fs::read_to_string(&run.task).expect("task"), task);
        let recorded = support::fixtures().join("../recorded").join(name);
        let text = std::fs::read_to_string(recorded.join("journal.jsonl")).expect("recorded");
        let expected: Vec<Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).expect("json line"))
            .collect();
        let actual = run.journal();
        assert_eq!(actual.len(), expected.len(), "{name}, entries");
        for (mut actual, mut expected) in actual.into_iter().zip(expected) {
            if actual["phase"] == "started" {
                // The digest is the one of the task file with the key, and no format is named.
                assert_eq!(actual["task_sha256"], sha256_hex(task.as_bytes()), "{name}");
                assert_eq!(actual.get("reply_format"), None, "{name}");
                actual["task_sha256"] = expected["task_sha256"].clone();
            }
            as_schema_1(&mut actual);
            steady(&mut actual);
            steady(&mut expected);
            assert_eq!(actual.to_string(), expected.to_string(), "{name}");
        }
        // The bundle holds the task file as the run got it. With the recorded one in its place
        // and the list of digests made again, the bundle is the recorded one.
        let evidence = bundle(&run);
        self::evidence(&evidence);
        let copied = std::fs::read_to_string(evidence.join("task.json")).expect("task.json");
        assert_eq!(copied, task, "{name}, task.json");
        std::fs::write(evidence.join("task.json"), &recorded_task).expect("task.json");
        let manifest: String = files(&evidence)
            .iter()
            .filter(|(file, _)| *file != "bundle.sha256")
            .map(|(file, bytes)| format!("{}  {file}\n", sha256_hex(bytes)))
            .collect();
        std::fs::write(evidence.join("bundle.sha256"), manifest).expect("bundle.sha256");
        assert_same_evidence(name, &evidence, &recorded.join("evidence"));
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
    let check = |kept: usize| {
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
    };
    // Each prefix only reads the completed run. The restarted run, its workspace, and its
    // loopback model are private to that case. Limit concurrent builds to three.
    const LANES: usize = 3;
    std::thread::scope(|scope| {
        for lane in 1..=LANES {
            let check = &check;
            let end = lines.len();
            scope.spawn(move || {
                for kept in (lane..end).step_by(LANES) {
                    check(kept);
                }
            });
        }
    });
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
    let mut run = unsandboxed(new_run("lost-verifying", &model));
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

    // Git runs this filter when the process checks out its copy of the base. That is after it
    // took the lease and right before its first action. A hook would not run.
    let lease = run.state().join("lease.json");
    let mut foreign: Value =
        serde_json::from_slice(&std::fs::read(&lease).expect("lease.json")).expect("json");
    foreign["token"] = Value::from("somebody else");
    foreign["epoch"] = Value::from(9);
    let other = run.root.join("foreign.json");
    std::fs::write(&other, foreign.to_string()).expect("foreign.json");
    let base = run.state().join("work/trusted-e1");
    let filter = format!("cp '{}' '{}' && cat", other.display(), lease.display());
    git(&base, &["config", "filter.lease.smudge", &filter]).expect("filter");
    std::fs::write(
        base.join(".git/info/attributes"),
        "src/lib.rs filter=lease\n",
    )
    .expect("write");

    let (code, output) = run.once();
    assert_eq!(code, 4, "{output}");
    assert!(output.to_string().contains("foreign_lease"), "{output}");
    assert_eq!((model.warmups(), model.hits()), (0, 0));
    assert_eq!(run.journal().len(), 4, "the lease, and nothing after it");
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
