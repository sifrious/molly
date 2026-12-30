//! A run of a task with two authorized files (MME-9364): a reply that also writes a protected
//! test is refused without the verifier and comes back to the model as a failure, and the next
//! reply changes both files in one candidate. The journal names every file of each reply.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use molly_run::{Options, run};
use molly_verify::sha256_hex;
use serde_json::{Value, json};

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "molly-run-multi-{label}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("dir");
        Self(dir.canonicalize().expect("real path"))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A model on a loopback address that gives these answers in turn, and the prompts it got.
fn model(responses: Vec<String>) -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    let (sender, receiver) = channel();
    thread::spawn(move || {
        let mut responses = responses.into_iter();
        loop {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
            let mut length = 0usize;
            let mut head = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap_or(0);
                }
                head.push_str(&line);
            }
            // A scripted model gives no list of models, and the list is no model request.
            if head.starts_with("GET /api/tags ") {
                let _ = write!(
                    stream,
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                continue;
            }
            let Some(response) = responses.next() else {
                break;
            };
            let mut body = vec![0u8; length];
            let _ = reader.read_exact(&mut body);
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let _ = sender.send(body["prompt"].as_str().unwrap_or_default().to_owned());
            let answer = json!({
                "response": response, "done": true, "prompt_eval_count": 10, "eval_count": 5
            })
            .to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (url, receiver)
}

/// A program in place of the verifier: it keeps each diff it gets in `log` and says PASS. The
/// real verifier is not under test here; what it is handed is.
fn verifier(root: &Path, log: &Path) -> PathBuf {
    let path = root.join("verifier.sh");
    std::fs::create_dir_all(log).expect("log");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = --diff ]; then diff=\"$2\"; fi\n  shift\ndone\nn=$(ls '{log}' | wc -l | tr -d ' ')\ncp \"$diff\" '{log}'/verified-$n.diff\nprintf '{{\"outcome\": \"PASS\", \"blockers\": []}}'\n",
            log = log.display()
        ),
    )
    .expect("script");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("mode");
    path
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/m1")
}

/// A task with two authorized files in `root`, and the workflow of the fixture without the
/// warm-up.
fn task(root: &Path) -> (PathBuf, PathBuf) {
    task_of(root, &["src/lib.rs", "src/two.rs"])
}

/// A task that may change `authorized` in `root` and asks for whole files
/// (`"bounded_edit": false`), and the workflow without the warm-up.
fn task_of(root: &Path, authorized: &[&str]) -> (PathBuf, PathBuf) {
    task_with(root, authorized, Some(false))
}

/// A task that may change `authorized` in `root`, with this `bounded_edit` when there is one,
/// and the workflow without the warm-up.
fn task_with(root: &Path, authorized: &[&str], bounded_edit: Option<bool>) -> (PathBuf, PathBuf) {
    let repo = root.join("repo");
    for (path, text) in [
        (
            "src/lib.rs",
            "pub fn add(a: i32, b: i32) -> i32 {\n    a - b\n}\n",
        ),
        ("src/two.rs", "pub fn two() -> i32 {\n    3\n}\n"),
        (
            "tests/arith.rs",
            "#[test]\nfn adds() {\n    assert_eq!(calc::add(2, 3), 5);\n}\n",
        ),
        (
            "Cargo.toml",
            "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
    ] {
        let file = repo.join(path);
        std::fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
        std::fs::write(file, text).expect("write");
    }
    let task = root.join("task.json");
    let mut body = json!({
        "id": "multi-file",
        "title": "Fix add and two",
        "description": "add returns the sum, and two returns 2.",
        "repo": "repo",
        "symbols": ["add", "two"],
        "acceptance": ["cargo test passes"],
        "authorized_files": authorized,
        "protected": ["tests/**", "Cargo.toml"],
        "verification": [{"cmd": ["cargo", "test", "--offline"], "timeout_s": 180}]
    });
    if let Some(bounded_edit) = bounded_edit {
        body["bounded_edit"] = json!(bounded_edit);
    }
    std::fs::write(&task, body.to_string()).expect("task");
    let text = std::fs::read_to_string(fixture().join("workflow.yaml")).expect("workflow");
    assert!(text.contains("warmup: true"));
    let workflow = root.join("workflow.yaml");
    std::fs::write(&workflow, text.replace("warmup: true", "warmup: false")).expect("workflow");
    (task, workflow)
}

/// A reply with the files envelope in a code block.
fn reply(files: &[(&str, &str)]) -> String {
    let files: Vec<Value> = files
        .iter()
        .map(|(path, content)| json!({"path": path, "content": content}))
        .collect();
    format!(
        "Here:\n```json\n{}\n```\n",
        json!({"summary": "s", "files": files})
    )
}

fn journal(state: &Path) -> Vec<Value> {
    std::fs::read_to_string(state.join("multi-1/journal.jsonl"))
        .expect("journal")
        .lines()
        .map(|line| serde_json::from_str(line).expect("line"))
        .collect()
}

#[test]
fn a_refused_reply_is_a_failure_and_the_next_one_changes_both_files() {
    let root = TempDir::new("run");
    let (task, workflow) = task(&root.0);
    let lib = "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n";
    let two = "pub fn two() -> i32 {\n    2\n}\n";
    let first = reply(&[
        ("src/lib.rs", lib),
        ("tests/arith.rs", "#[test]\nfn adds() {}\n"),
    ]);
    let second = reply(&[("src/two.rs", two), ("src/lib.rs", lib)]);
    let (url, prompts) = model(vec![first, second]);
    let log = root.0.join("verified");
    let options = Options {
        consent: None,
        task,
        workflow,
        evidence_root: root.0.join("evidence"),
        verifier: verifier(&root.0, &log),
        ollama_url: url,
        state_root: root.0.join("state"),
        run_id: Some("multi-1".to_owned()),
        lease_ttl_ms: 60_000,
        tracker: None,
    };

    let summary = run(&options).expect("run");
    assert_eq!(summary.verdict, "PASS");

    // The verifier saw the second reply only, with both files in one diff.
    let mut verified: Vec<_> = std::fs::read_dir(&log)
        .expect("log")
        .map(|entry| entry.expect("entry").path())
        .collect();
    verified.sort();
    assert_eq!(verified.len(), 1, "{verified:?}");
    let diff = std::fs::read_to_string(&verified[0]).expect("diff");
    assert!(diff.contains("+++ b/src/lib.rs\n"), "{diff}");
    assert!(diff.contains("+++ b/src/two.rs\n"), "{diff}");
    assert!(
        diff.contains("+    a + b\n") && diff.contains("+    2\n"),
        "{diff}"
    );
    assert!(!diff.contains("tests/arith.rs"), "{diff}");

    // The repair heard why the first reply was refused.
    // A task with two files gets the envelope prompt, which names both.
    let first_prompt = prompts.recv().expect("first prompt");
    assert!(
        first_prompt.contains("Reply with a single ```json code block and nothing else."),
        "{first_prompt}"
    );
    assert!(
        first_prompt.contains("You may change only the files in [\"src/lib.rs\",\"src/two.rs\"]."),
        "{first_prompt}"
    );
    assert!(
        !first_prompt.contains("complete new contents of `src/lib.rs`"),
        "{first_prompt}"
    );
    let repair = prompts.recv().expect("repair prompt");
    assert!(repair.contains("candidate_refused"), "{repair}");
    assert!(
        repair.contains("protected_path: tests/arith.rs"),
        "{repair}"
    );

    // The journal names each file of each reply, and says who refused the first.
    let results: Vec<Value> = journal(&options.state_root)
        .into_iter()
        .filter(|entry| entry["phase"] == "result" && entry["command"] == "verify")
        .map(|entry| entry["result"].clone())
        .collect();
    assert_eq!(results.len(), 2, "{results:?}");
    assert_eq!(
        results[0]["verdict"],
        json!({
            "outcome": "FAIL",
            "blockers": ["candidate_refused", "protected_path: tests/arith.rs"],
            "refused_by": "molly-run"
        })
    );
    assert_eq!(results[0]["diff"], "");
    let record = |path: &str, content: &str| json!({"path": path, "sha256": sha256_hex(content.as_bytes()), "bytes": content.len()});
    assert_eq!(
        results[0]["files"],
        json!([
            record("src/lib.rs", lib),
            record("tests/arith.rs", "#[test]\nfn adds() {}\n")
        ])
    );
    assert_eq!(results[1]["verdict"]["outcome"], "PASS");
    assert_eq!(results[1]["diff"], diff);
    assert_eq!(
        results[1]["files"],
        json!([record("src/two.rs", two), record("src/lib.rs", lib)])
    );
}

/// A reply that is not the envelope is refused too, and the run ends in a FAIL, never a pass,
/// when all three attempts are refused.
#[test]
fn a_run_whose_every_reply_is_refused_fails() {
    let root = TempDir::new("refused");
    let (task, workflow) = task(&root.0);
    let plain = "```rust\npub fn add(a: i32, b: i32) -> i32 { a + b }\n```\n".to_owned();
    let twice = reply(&[("src/lib.rs", "a\n"), ("src/lib.rs", "b\n")]);
    let escape = reply(&[("src/../../outside.rs", "x\n")]);
    let (url, _prompts) = model(vec![plain, twice, escape]);
    let log = root.0.join("verified");
    let options = Options {
        consent: None,
        task,
        workflow,
        evidence_root: root.0.join("evidence"),
        verifier: verifier(&root.0, &log),
        ollama_url: url,
        state_root: root.0.join("state"),
        run_id: Some("multi-1".to_owned()),
        lease_ttl_ms: 60_000,
        tracker: None,
    };

    let summary = run(&options).expect("run");
    assert_eq!(summary.verdict, "FAIL");
    assert_eq!(std::fs::read_dir(&log).expect("log").count(), 0);

    let verdicts: Vec<Value> = journal(&options.state_root)
        .into_iter()
        .filter(|entry| entry["phase"] == "result" && entry["command"] == "verify")
        .map(|entry| entry["result"]["verdict"].clone())
        .collect();
    assert_eq!(verdicts.len(), 3, "{verdicts:?}");
    let first = verdicts[0]["blockers"][1].as_str().expect("blocker");
    assert!(first.starts_with("reply_not_files_envelope: "), "{first}");
    assert_eq!(
        verdicts[1]["blockers"],
        json!(["candidate_refused", "duplicate_path: src/lib.rs"])
    );
    assert_eq!(
        verdicts[2]["blockers"],
        json!(["candidate_refused", "path_escape: src/../../outside.rs"])
    );
    // The path would have led from the checkout to the work directory of the run.
    assert!(!options.state_root.join("multi-1/work/outside.rs").exists());
    assert!(options.state_root.join("multi-1/work").is_dir());
}

/// A run of one file writes the journal it always wrote: a verify result has the diff and the
/// verdict, and no list of files.
#[test]
fn a_run_of_one_file_keeps_its_journal() {
    let root = TempDir::new("one");
    let (task, workflow) = task_of(&root.0, &["src/lib.rs"]);
    let code = "```rust\npub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n```\n".to_owned();
    let (url, prompts) = model(vec![code]);
    let log = root.0.join("verified");
    let options = Options {
        consent: None,
        task,
        workflow,
        evidence_root: root.0.join("evidence"),
        verifier: verifier(&root.0, &log),
        ollama_url: url,
        state_root: root.0.join("state"),
        run_id: Some("multi-1".to_owned()),
        lease_ttl_ms: 60_000,
        tracker: None,
    };
    let summary = run(&options).expect("run");
    assert_eq!(summary.verdict, "PASS");
    let prompt = prompts.recv().expect("prompt");
    assert!(
        prompt.contains(
            "Reply with the complete new contents of `src/lib.rs` in a single ```rust code block"
        ),
        "{prompt}"
    );
    let results: Vec<Value> = journal(&options.state_root)
        .into_iter()
        .filter(|entry| entry["phase"] == "result" && entry["command"] == "verify")
        .map(|entry| entry["result"].clone())
        .collect();
    assert_eq!(results.len(), 1, "{results:?}");
    let keys: Vec<&String> = results[0].as_object().expect("object").keys().collect();
    assert_eq!(keys, ["diff", "verdict"]);
    // A run that asks for whole files names no reply format, as before exact edits.
    let started = &journal(&options.state_root)[0..4]
        .iter()
        .find(|entry| entry["phase"] == "started")
        .cloned()
        .expect("started");
    assert!(started.get("reply_format").is_none(), "{started}");
    assert!(
        results[0]["diff"]
            .as_str()
            .expect("diff")
            .contains("+    a + b\n")
    );
}

/// The options of a run of `task` with a model at `url`.
fn options(root: &Path, task: PathBuf, workflow: PathBuf, url: String, log: &Path) -> Options {
    Options {
        consent: None,
        task,
        workflow,
        evidence_root: root.join("evidence"),
        verifier: verifier(root, log),
        ollama_url: url,
        state_root: root.join("state"),
        run_id: Some("multi-1".to_owned()),
        lease_ttl_ms: 60_000,
        tracker: None,
    }
}

/// A reply with exact edits in a code block.
fn edits(edits: &[(&str, &str, &str)], new_files: &[(&str, &str)]) -> String {
    let edits: Vec<Value> = edits
        .iter()
        .map(|(path, find, replace)| json!({"path": path, "find": find, "replace": replace}))
        .collect();
    let mut body = json!({"edits": edits});
    if !new_files.is_empty() {
        body["new_files"] = new_files
            .iter()
            .map(|(path, content)| json!({"path": path, "content": content}))
            .collect();
    }
    format!("Here:\n```json\n{body}\n```\n")
}

fn verify_results(state: &Path) -> Vec<Value> {
    journal(state)
        .into_iter()
        .filter(|entry| entry["phase"] == "result" && entry["command"] == "verify")
        .map(|entry| entry["result"].clone())
        .collect()
}

/// A task that says nothing about `bounded_edit` gets exact edits, for one file or more. The
/// runner applies them to the base: a missing anchor, an ambiguous anchor and whole contents for
/// a file that exists are refused unwritten and come back to the model, and the reply that fits
/// changes two files and creates a third in one candidate.
#[test]
fn a_run_applies_exact_edits_by_default_and_refuses_what_does_not_fit() {
    let root = TempDir::new("exact");
    let (task, workflow) = task_with(&root.0, &["src/lib.rs", "src/two.rs", "src/three.rs"], None);
    let lib = "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n";
    let two = "pub fn two() -> i32 {\n    2\n}\n";
    let three = "pub fn three() -> i32 {\n    3\n}\n";
    let first = edits(
        &[("src/lib.rs", "a * b", "a + b"), ("src/three.rs", "x", "y")],
        &[("src/two.rs", two)],
    );
    let second = edits(
        &[("src/lib.rs", "i32", "i64"), ("src/two.rs", "3", "3")],
        &[],
    );
    let third = edits(
        &[
            ("src/two.rs", "    3\n", "    2\n"),
            ("src/lib.rs", "a - b", "a + b"),
        ],
        &[("src/three.rs", three)],
    );
    let (url, prompts) = model(vec![first, second, third]);
    let log = root.0.join("verified");
    let options = options(&root.0, task, workflow, url, &log);

    let summary = run(&options).expect("run");
    assert_eq!(summary.verdict, "PASS");

    // The verifier saw the third reply only: two changed lines and one new file.
    let mut verified: Vec<_> = std::fs::read_dir(&log)
        .expect("log")
        .map(|entry| entry.expect("entry").path())
        .collect();
    verified.sort();
    assert_eq!(verified.len(), 1, "{verified:?}");
    let diff = std::fs::read_to_string(&verified[0]).expect("diff");
    for line in [
        "+++ b/src/lib.rs\n",
        "-    a - b\n+    a + b\n",
        "+++ b/src/two.rs\n",
        "-    3\n+    2\n",
        "+++ b/src/three.rs\n",
        "+pub fn three() -> i32 {\n",
    ] {
        assert!(diff.contains(line), "{line:?} in {diff}");
    }

    let first_prompt = prompts.recv().expect("first prompt");
    assert!(
        first_prompt.contains("It holds one JSON object: {\"edits\": [{\"path\""),
        "{first_prompt}"
    );
    assert!(
        first_prompt.contains("Never return the whole of a file that exists."),
        "{first_prompt}"
    );
    assert!(
        first_prompt.contains(
            "You may change only the files in [\"src/lib.rs\",\"src/two.rs\",\"src/three.rs\"]."
        ),
        "{first_prompt}"
    );
    assert!(
        !first_prompt.contains("complete new contents"),
        "{first_prompt}"
    );
    let repair = prompts.recv().expect("repair prompt");
    assert!(
        repair.contains("edit_anchor_missing: src/lib.rs (edit 1)"),
        "{repair}"
    );

    let results = verify_results(&options.state_root);
    assert_eq!(results.len(), 3, "{results:?}");
    assert_eq!(
        results[0]["verdict"],
        json!({
            "outcome": "FAIL",
            "blockers": [
                "candidate_refused",
                "edit_anchor_missing: src/lib.rs (edit 1); find must be copied exactly from the file",
                "edit_target_missing: src/three.rs does not exist; give its contents in new_files",
                "full_file_replacement: src/two.rs exists; change it with edits"
            ],
            "refused_by": "molly-run"
        })
    );
    assert_eq!(
        results[1]["verdict"]["blockers"],
        json!([
            "candidate_refused",
            "edit_anchor_ambiguous: src/lib.rs (edit 1); find occurs more than once, so copy more of the lines around it",
            "edit_no_change: src/two.rs (edit 2)"
        ])
    );
    assert_eq!(results[0]["diff"], "");
    assert_eq!(results[1]["diff"], "");
    // The journal names the whole of each file that the edits made, in the order of the reply.
    let record = |path: &str, content: &str| json!({"path": path, "sha256": sha256_hex(content.as_bytes()), "bytes": content.len()});
    assert_eq!(results[2]["verdict"]["outcome"], "PASS");
    assert_eq!(results[2]["diff"], diff);
    assert_eq!(
        results[2]["files"],
        json!([
            record("src/two.rs", two),
            record("src/lib.rs", lib),
            record("src/three.rs", three)
        ])
    );

    // The run says which reply format its prompts and replies have.
    let started = journal(&options.state_root)
        .into_iter()
        .find(|entry| entry["phase"] == "started")
        .expect("started");
    assert_eq!(started["reply_format"], "molly.edits.v1");
}

/// Exact edits cannot reach past the task: an edit to a protected test and whole files in the
/// envelope of a task that opted out are both refused, and a run of one file passes with one
/// edit and the journal it always wrote.
#[test]
fn exact_edits_keep_the_scope_of_the_task_and_a_run_of_one_file_keeps_its_journal() {
    let root = TempDir::new("exact-one");
    let (task, workflow) = task_with(&root.0, &["src/lib.rs"], Some(true));
    let protected = edits(
        &[
            ("src/lib.rs", "a - b", "a + b"),
            ("tests/arith.rs", "5", "-1"),
        ],
        &[],
    );
    let envelope = reply(&[(
        "src/lib.rs",
        "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n",
    )]);
    let fixed = edits(&[("src/lib.rs", "a - b", "a + b")], &[]);
    let (url, _prompts) = model(vec![protected, envelope, fixed]);
    let log = root.0.join("verified");
    let options = options(&root.0, task, workflow, url, &log);

    let summary = run(&options).expect("run");
    assert_eq!(summary.verdict, "PASS");
    assert_eq!(std::fs::read_dir(&log).expect("log").count(), 1);

    let results = verify_results(&options.state_root);
    assert_eq!(results.len(), 3, "{results:?}");
    assert_eq!(
        results[0]["verdict"]["blockers"],
        json!(["candidate_refused", "protected_path: tests/arith.rs"])
    );
    let whole = results[1]["verdict"]["blockers"][1]
        .as_str()
        .expect("blocker");
    assert!(
        whole.starts_with("reply_not_edits: unknown field `files`"),
        "{whole}"
    );
    let diff = results[2]["diff"].as_str().expect("diff");
    assert!(diff.contains("-    a - b\n+    a + b\n"), "{diff}");
    let keys: Vec<&String> = results[2].as_object().expect("object").keys().collect();
    assert_eq!(keys, ["diff", "verdict"]);
}
