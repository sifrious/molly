//! The file that the model rewrites: one that it cannot see, and one that is not there yet.

mod support;

use molly_verify::git;
use serde_json::{Value, json};
use support::files::with_own_files;
use support::{FIXED, FakeOllama, Reply, Run, fake_ollama};

/// A run of its own copy of the fixture. `change` gets the directory of the repository and the
/// task.
fn run_with(
    run_id: &'static str,
    model: &FakeOllama,
    change: impl FnOnce(&std::path::Path, &mut Value),
) -> Run {
    let run = with_own_files(Run::new(run_id, &model.url));
    let text = std::fs::read(&run.task).expect("task.json");
    let mut task: Value = serde_json::from_slice(&text).expect("json");
    change(&run.task.with_file_name("calc"), &mut task);
    std::fs::write(&run.task, task.to_string()).expect("task.json");
    run
}

/// The right reply for the function that the task is about, and none for the rest of the file.
/// The tests do not notice, so a run that asked would end in PASS.
#[test]
fn a_file_that_the_model_cannot_see_ends_the_run_before_it_is_asked() {
    let more = "\n/// Nothing tests this one.\npub fn other() {}\n";
    let large = more.repeat(400);
    let tokens = |before: &str| (before.len() + large.len()).div_ceil(4);
    let ignored = Some("left out by .gitignore");
    for (label, file, added, reason) in [
        ("large", "src/lib.rs", large.as_bytes(), None),
        (
            "no-text",
            "src/lib.rs",
            b"\n// caf\xe9\n",
            Some("not valid text"),
        ),
        ("ignored", ".gitignore", b"/src/lib.rs\n", ignored),
        ("ignored-deep", "src/.gitignore", b"*.rs\n", ignored),
    ] {
        let model = fake_ollama(vec![Reply::Answer(FIXED)]);
        let mut expected = String::new();
        let run = run_with("unseen", &model, |repo, _| {
            let path = repo.join(file);
            let before = std::fs::read_to_string(&path).unwrap_or_default();
            std::fs::write(&path, [before.as_bytes(), added].concat()).expect(file);
            let tokens = tokens(&before);
            let over = format!("over max_context_tokens: {tokens} of 4096 tokens");
            let reason = reason.map_or(over, str::to_owned);
            expected = format!("authorized_file_not_shown: src/lib.rs ({reason})");
        });
        let (code, summary) = run.once();
        assert_eq!(code, 3, "{label}: {summary}");
        assert_eq!(summary["verdict"], "NOT_RUN", "{label}");
        assert_eq!((model.warmups(), model.hits()), (0, 0), "{label}");
        assert_eq!(summary["attempts"], 0, "{label}");
        let verdict = run.root.join("evidence/unseen/verdict.json");
        let verdict = std::fs::read(verdict).expect("verdict.json");
        let verdict: Value = serde_json::from_slice(&verdict).expect("json");
        assert_eq!(verdict["blockers"], json!([expected]), "{label}");
        let _ = std::fs::remove_dir_all(&run.root);
    }
}

/// The first reply is wrong, so there is a second attempt. It starts from the base again, and
/// the file is not in the base.
#[test]
fn a_run_creates_a_file_and_its_directory() {
    let reply = |sum: &str| -> &'static str {
        let code = format!("```rust\npub fn area(side: i64) -> i64 {{\n    {sum}\n}}\n```\n");
        Box::leak(code.into_boxed_str())
    };
    let model = fake_ollama(vec![
        Reply::Answer(reply("side + side")),
        Reply::Answer(reply("side * side")),
    ]);
    let run = run_with("new", &model, |repo, task| {
        let source = "pub mod shapes {\n    pub mod square;\n}\n";
        std::fs::write(repo.join("src/lib.rs"), source).expect("lib.rs");
        let test =
            "#[test]\nfn a_square() {\n    assert_eq!(m1calc::shapes::square::area(3), 9);\n}\n";
        std::fs::write(repo.join("tests/arith.rs"), test).expect("arith.rs");
        task["authorized_files"] = json!(["src/shapes/square.rs"]);
    });
    let (code, summary) = run.once();
    assert_eq!(
        (code, &summary["verdict"]),
        (0, &json!("PASS")),
        "{summary}"
    );
    assert_eq!(model.hits(), 2);

    let patch = |path: &str| std::fs::read_to_string(run.root.join(path)).expect(path);
    let last = patch("evidence/new/candidate.diff");
    for (patch, sum) in [
        (
            patch("state/new/work/verify-001-e1/candidate.diff"),
            "side + side",
        ),
        (last.clone(), "side * side"),
    ] {
        assert!(patch.contains("new file mode 100644\n"), "{patch}");
        assert!(patch.contains("+++ b/src/shapes/square.rs\n"), "{patch}");
        assert_eq!(patch.matches("side").count(), 3, "{patch}");
        assert!(patch.contains(sum), "{patch}");
    }

    // The patch is for a person, who applies it to the repository of the task.
    let repo = run.task.with_file_name("calc");
    assert!(
        !repo.join("src/shapes").exists(),
        "the run wrote to its own copy"
    );
    std::fs::write(run.root.join("new.diff"), last).expect("patch");
    git(&repo, &["apply", "../../new.diff"]).expect("the patch applies");
    let code = std::fs::read_to_string(repo.join("src/shapes/square.rs")).expect("square.rs");
    assert!(code.contains("side * side"), "{code}");
    let _ = std::fs::remove_dir_all(&run.root);
}
