//! The file that the model rewrites: one that it cannot see, and one that is not there yet.

mod support;

use molly_verify::git;
use serde_json::{Value, json};
use support::files::with_own_files;
use support::{
    FIXED, FIXED_CODE, FakeOllama, Reply, Run, fake_ollama, fixed_in, kill_9, new_file_reply,
    wait_until,
};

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
        let code = format!("pub fn area(side: i64) -> i64 {{\n    {sum}\n}}\n");
        new_file_reply("src/shapes/square.rs", &code)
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

/// Put a file with the function of the task, and one that nothing tests, at `path`. `src/lib.rs`
/// takes the functions from there.
fn move_the_code(repo: &std::path::Path, path: &str) {
    let file = repo.join("src").join(path);
    std::fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
    let code = std::fs::read_to_string(repo.join("src/lib.rs")).expect("lib.rs");
    let code = code.replace("//! ", "// ");
    std::fs::write(file, format!("{code}\npub fn untested() {{}}\n")).expect("code");
    use_the_code(repo, path);
}

fn use_the_code(repo: &std::path::Path, path: &str) {
    let source = format!("#[path = \"{path}\"]\nmod aim;\npub use aim::{{add, sub}};\n");
    std::fs::write(repo.join("src/lib.rs"), source).expect("lib.rs");
}

/// The disk of a Mac does not look at the case of letters, so there `src/Target/aim.rs` is
/// `src/target/aim.rs`. The copy of a run does not have it, and the model would write a new one.
#[test]
fn a_file_that_the_copy_leaves_out_is_refused_in_any_letters() {
    for (there, named) in [("src/target/aim.rs", "src/Target/aim.rs"), (".env", ".ENV")] {
        let model = fake_ollama(vec![Reply::Answer(FIXED)]);
        let mut same = false;
        let run = run_with("letters", &model, |repo, task| {
            move_the_code(repo, "target/aim.rs");
            std::fs::write(repo.join(".env"), "APP_NAME=calc\n").expect(".env");
            assert!(repo.join(there).exists());
            same = repo.join(named).exists();
            task["authorized_files"] = json!([named]);
        });
        // On a disk that looks at the case, this is the name of a file that is not there.
        if same {
            let output = run.command().output().expect("molly-core run");
            let error = String::from_utf8_lossy(&output.stderr);
            let expected = format!(
                "authorized_files names {named}. The repository has this file, but the copy that a run works on does not, because it leaves out the .env files and the target directories. So the run cannot change it.\n"
            );
            assert_eq!(output.status.code(), Some(1), "{error}");
            assert!(error.ends_with(&expected), "{error}");
            assert_eq!((model.warmups(), model.hits()), (0, 0), "{named}");
            assert!(!run.root.join("evidence/letters").exists(), "{named}");
        }
        let _ = std::fs::remove_dir_all(&run.root);
    }
}

/// The copy has a directory that is named like this, so the model sees the file. The scope check
/// folds case for the names a copy leaves out (R3 decision 9b), so a reply that writes it is
/// refused: on a Mac `src/Target/` and `src/target/` are one folder.
#[test]
fn a_file_in_a_directory_named_target_with_a_capital_letter_is_refused_when_written() {
    let model = fake_ollama(vec![Reply::Answer(fixed_in("src/Target/aim.rs"))]);
    let run = run_with("capital", &model, |repo, task| {
        move_the_code(repo, "Target/aim.rs");
        task["authorized_files"] = json!(["src/Target/aim.rs"]);
    });
    let (code, summary) = run.once();
    assert_eq!(code, 1, "{summary}");
    let journal =
        std::fs::read_to_string(run.root.join("state/capital/journal.jsonl")).expect("journal");
    assert!(journal.contains("candidate_refused"), "{journal}");
    assert!(journal.contains("left_out_path"), "{journal}");
    let _ = std::fs::remove_dir_all(&run.root);
}

/// The base is frozen, so a file that somebody adds to the given repository changes nothing.
#[test]
fn a_run_goes_on_when_the_new_file_is_there_in_the_meantime() {
    let created = new_file_reply("src/aim.rs", FIXED_CODE);
    let model = fake_ollama(vec![Reply::Hang, Reply::Answer(created)]);
    let run = run_with("meantime", &model, |repo, task| {
        use_the_code(repo, "aim.rs");
        task["authorized_files"] = json!(["src/aim.rs"]);
    });
    let mut child = run.spawn();
    wait_until("the first request", || model.hits() >= 1);
    kill_9(&mut child);
    run.expire_lease();
    let repo = run.task.with_file_name("calc");
    std::fs::write(repo.join("src/aim.rs"), "// Somebody was faster.\n").expect("aim.rs");

    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    let patch = std::fs::read_to_string(run.root.join("evidence/meantime/candidate.diff"));
    let patch = patch.expect("candidate.diff");
    assert!(patch.contains("new file mode 100644\n"), "{patch}");
    let _ = std::fs::remove_dir_all(&run.root);
}

/// Names with a space, with a letter that is one character or two, and one that Git writes in
/// quotes. The task, the disk, the patch and the verifier mean the same file.
#[test]
fn a_run_changes_a_file_whatever_its_name_is() {
    for (run_id, name) in [
        ("space", "a b.rs"),
        ("one-character", "gr\u{fc}n.rs"),
        ("two-characters", "mu\u{308}de.rs"),
        ("quote", "a\"b.rs"),
    ] {
        let file = format!("src/{name}");
        let model = fake_ollama(vec![Reply::Answer(fixed_in(&file))]);
        let run = run_with(run_id, &model, |repo, task| {
            let lib = repo.join("src/lib.rs");
            std::fs::rename(&lib, repo.join(&file)).expect("rename");
            let uses = format!("#[path = {name:?}]\nmod sums;\npub use sums::{{add, sub}};\n");
            std::fs::write(&lib, uses).expect("lib.rs");
            task["authorized_files"] = json!([file]);
        });
        let (code, summary) = run.once();
        let verdict = run.root.join("evidence").join(run_id).join("verdict.json");
        let verdict = std::fs::read_to_string(verdict).expect("verdict.json");
        assert_eq!(code, 0, "{name}: {verdict}");
        assert_eq!(summary["verdict"], "PASS", "{name}");
        assert_eq!(model.hits(), 1, "{name}");
        let _ = std::fs::remove_dir_all(&run.root);
    }
}
