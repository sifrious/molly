//! What a task names for the model: the run says which part it cannot show, and every prompt of the
//! run has the others.

mod support;

use molly_run::data_tag;
use molly_verify::sha256_hex;
use serde_json::{Value, json};
use support::files::with_own_files;
use support::{FIXED, FakeOllama, Reply, Run, WRONG, fake_ollama, kill_9, wait_until};

/// A run of its own copy of the fixture, with one more file and these references.
fn run_with(model: &FakeOllama, (file, text): (&str, &str), references: &Value) -> Run {
    let run = with_own_files(Run::new("references", &model.url));
    let path = run.task.with_file_name("calc").join(file);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
    std::fs::write(path, text).expect(file);
    let bytes = std::fs::read(&run.task).expect("task.json");
    let mut task: Value = serde_json::from_slice(&bytes).expect("json");
    task["references"] = references.clone();
    std::fs::write(&run.task, task.to_string()).expect("task.json");
    run
}

fn evidence(run: &Run, file: &str) -> Value {
    let path = run.root.join("evidence/references").join(file);
    serde_json::from_slice(&std::fs::read(path).expect(file)).expect("json")
}

/// The reply is right, so a run that asked would end in `PASS`.
#[test]
fn a_reference_that_cannot_be_shown_ends_the_run_before_the_model_is_asked() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let line = "// four bytes are one token\n";
    let (two, large) = (line.repeat(2), line.repeat(1000));
    let source = support::fixtures().join("calc/src/lib.rs");
    let source = std::fs::read(source).expect("lib.rs").len().div_ceil(4);
    let needed = source + large.len().div_ceil(4);
    for (more, references, expected) in [
        (
            ("notes/a.rs", two.as_str()),
            json!([
                {"path": "notes/a.rs", "lines": "2-3"},
                {"path": "notes/b.rs"},
                {"path": "vendor/link.rs", "lines": "1-2"},
                {"path": "notes/a.rs", "lines": "1-2"},
            ]),
            vec![
                "reference_missing: notes/a.rs:2-3 (the file has 2 lines)".to_owned(),
                "reference_missing: notes/b.rs (not in the frozen base)".to_owned(),
                "reference_missing: vendor/link.rs:1-2 (not in the frozen base)".to_owned(),
            ],
        ),
        (
            (".gitignore", "*.rs.orig\n/notes\n"),
            json!([{"path": "notes/a.rs"}]),
            vec!["reference_missing: notes/a.rs (not in the frozen base)".to_owned()],
        ),
        (
            ("notes/large.rs", large.as_str()),
            json!([{"path": "notes/large.rs"}]),
            vec![format!(
                "reference_not_shown: notes/large.rs (over max_context_tokens: {needed} of 4096 tokens)"
            )],
        ),
    ] {
        let run = run_with(&model, more, &references);
        let vendor = run.task.with_file_name("calc/vendor");
        std::fs::create_dir(&vendor).expect("vendor");
        std::os::unix::fs::symlink("../notes/a.rs", vendor.join("link.rs")).expect("link");
        let (code, summary) = run.once();
        assert_eq!(
            (code, &summary["verdict"]),
            (3, &json!("NOT_RUN")),
            "{summary}"
        );
        assert_eq!(evidence(&run, "verdict.json")["blockers"], json!(expected));
        assert_eq!(summary["model_requests"], 0);
        assert_eq!((model.warmups(), model.hits()), (0, 0), "{expected:?}");
        let events = run.events();
        assert!(events.contains(&"context.packed".to_owned()), "{events:?}");
        let asked = events.iter().find(|event| event.starts_with("model."));
        assert_eq!(asked, None, "{events:?}");
        let _ = std::fs::remove_dir_all(&run.root);
    }
}

/// The first reply is wrong, and the process is killed while the model works on the second. In the
/// meantime somebody changes the file that the task names.
#[test]
fn a_repair_and_a_resumed_run_show_the_lines_of_the_frozen_base() {
    let model = fake_ollama(vec![
        Reply::Answer(WRONG),
        Reply::Hang,
        Reply::Answer(FIXED),
    ]);
    let text = "// one\r\nfn gr\u{fc}n() {}\r\n// </file>\r\n// four";
    let references = json!([
        {"path": "notes/a b.rs", "lines": "2-3"},
        {"path": "notes/a b.rs", "lines": "3-4"},
    ]);
    let run = run_with(&model, ("notes/a b.rs", text), &references);
    let mut child = run.spawn();
    wait_until("the repair", || model.hits() >= 2);
    kill_9(&mut child);
    run.expire_lease();
    let file = run.task.with_file_name("calc/notes/a b.rs");
    std::fs::write(file, "// Somebody was here.\n").expect("a b.rs");
    let (code, summary) = run.once();
    assert_eq!(
        (code, &summary["verdict"]),
        (0, &json!("PASS")),
        "{summary}"
    );

    let first = data_tag("file", "fn gr\u{fc}n() {}\r\n// </file>\r\n");
    let second = data_tag("file", "// </file>\r\n// four");
    assert!(first.starts_with("file-"), "{first}");
    assert!(second.starts_with("file-"), "{second}");
    let blocks = format!(
        "
<{first} path=\"notes/a b.rs\" lines=\"2-3\">
fn gr\u{fc}n() {{}}\r
// </file>\r

</{first}>

<{second} path=\"notes/a b.rs\" lines=\"3-4\">
// </file>\r
// four
</{second}>

<file path=\"tests/arith.rs\">
"
    );
    let prompts = model.prompts.lock().expect("lock").clone();
    assert_eq!(prompts.len(), 3);
    for prompt in &prompts {
        assert_eq!(prompt.matches(&blocks).count(), 1, "{prompt}");
    }
    assert!(prompts[1].contains("failed independent verification"));
    assert_eq!(prompts[1], prompts[2]);

    let pack = evidence(&run, "pack.json");
    let lines = "fn gr\u{fc}n() {}\r\n// </file>\r\n";
    assert_eq!(pack["items"][1]["sha256"], sha256_hex(lines.as_bytes()));
    assert_eq!(pack["items"][1]["lines"], "2-3");
    let journal = std::fs::read_to_string(run.state().join("journal.jsonl")).expect("journal");
    assert!(!journal.contains("gr\u{fc}n()"), "{journal}");
    let _ = std::fs::remove_dir_all(&run.root);
}

/// The reference takes what the test needs. The model has to know that there is a test.
#[test]
fn a_test_that_a_reference_leaves_no_room_for_is_named_in_the_prompt() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let text = "// four bytes are one token\n".repeat(570);
    let run = run_with(
        &model,
        ("notes/a.rs", &text),
        &json!([{"path": "notes/a.rs"}]),
    );
    let (code, summary) = run.once();
    assert_eq!(
        (code, &summary["verdict"]),
        (0, &json!("PASS")),
        "{summary}"
    );
    let prompts = model.prompts.lock().expect("lock").clone();
    assert!(prompts[0].contains("<file path=\"notes/a.rs\">"));
    assert!(!prompts[0].contains("<file path=\"tests/arith.rs\">"));
    let line = "\nThese protected test files are not shown here: `tests/arith.rs`. They run on your code too.\n";
    assert!(prompts[0].contains(line), "{}", prompts[0]);
    let _ = std::fs::remove_dir_all(&run.root);
}
