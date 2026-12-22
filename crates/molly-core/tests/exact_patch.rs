//! A person applies `candidate.diff` from the evidence. When that file is not the patch
//! that was checked, the commands that name the run say so, and say where the exact one is.

mod support;

use std::path::PathBuf;
use std::process::{Command, Output};

use support::secrets::{PASSWORD_VARIABLE, assert_clean, assert_raw, password, reply};
use support::{FIXED, Reply, Run, fake_ollama, fixtures};

const WARNING: &str = "evidence.warn: candidate.diff is not the exact patch that was checked: a secret in it was replaced, or the file was changed. Do not apply it. The exact patch is ";

/// A finished run whose model answered with this reply, and what it wrote to stderr.
fn finished_run(reply: &'static str) -> (Run, String) {
    let model = fake_ollama(vec![Reply::Answer(reply)]);
    let mut run = Run::new("exact", &model.url);
    run.env.push((PASSWORD_VARIABLE.to_owned(), password()));
    let output = run.command().output().expect("molly-core run");
    let (summary, warning) = streams(&output);
    assert_eq!(output.status.code(), Some(0), "{summary}{warning}");
    (run, warning)
}

/// Stdout and stderr, without the line a run without a hand-off starts its stderr with.
fn streams(output: &Output) -> (String, String) {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let stderr = text(&output.stderr);
    let stderr = match stderr.split_once('\n') {
        Some((first, rest)) if first.starts_with("molly-core run: no gate ran.") => rest.to_owned(),
        _ => stderr,
    };
    (text(&output.stdout), stderr)
}

/// What a replay, `show` and `show --json` write to stderr. The password is not in the
/// environment of `show`. Their stdout stays as it is for a program that reads it.
fn warnings(run: &Run) -> [String; 3] {
    let stderr = |command: &mut Command, json: bool| {
        let output = command.output().expect("molly-core");
        let (stdout, stderr) = streams(&output);
        assert!(output.status.success(), "{stdout}{stderr}");
        assert!(!stdout.contains("evidence.warn"), "{stdout}");
        if json {
            serde_json::from_str::<serde_json::Value>(&stdout).expect("one JSON document");
        }
        stderr
    };
    [
        stderr(&mut run.command(), true),
        stderr(&mut run.reader(&["show", run.run_id]), false),
        stderr(&mut run.reader(&["show", run.run_id, "--json"]), true),
    ]
}

fn checked_diff(run: &Run) -> PathBuf {
    run.state().join("work/verify-001-e1/candidate.diff")
}

fn evidence(run: &Run) -> PathBuf {
    run.root.join("evidence/exact/candidate.diff")
}

#[test]
fn a_replaced_secret_is_said_and_the_exact_patch_is_named() {
    let (run, warning) = finished_run(reply("a + b"));
    let path = checked_diff(&run);
    let expected = format!("{WARNING}{}\n", path.display());
    assert_eq!(warning, expected);
    assert_eq!(warnings(&run), [&expected; 3].map(String::clone));
    let diff = std::fs::read_to_string(evidence(&run)).expect("candidate.diff");
    assert_clean(&diff);

    // The file that the line names is the patch with the secrets, and it applies.
    assert_raw(&std::fs::read_to_string(&path).expect("the exact patch"));
    let copy = run.root.join("calc");
    support::files::copy(&fixtures().join("calc"), &copy);
    let status = Command::new("git")
        .current_dir(&copy)
        .args(["apply", "--check"])
        .arg(&path)
        .status();
    assert!(status.expect("git").success());
    let _ = std::fs::remove_dir_all(&run.root);
}

#[test]
fn a_file_that_somebody_changed_is_said_too() {
    let (run, warning) = finished_run(FIXED);
    assert_eq!(warning, "");
    assert_eq!(warnings(&run), [""; 3].map(str::to_owned));
    let diff = std::fs::read_to_string(evidence(&run)).expect("candidate.diff");
    std::fs::write(evidence(&run), format!("{diff}\n")).expect("change");
    let expected = format!("{WARNING}{}\n", checked_diff(&run).display());
    assert_eq!(warnings(&run), [&expected; 3].map(String::clone));
    let _ = std::fs::remove_dir_all(&run.root);
}

/// `--state` is often a path inside the current directory. The line is read somewhere else.
#[test]
fn the_exact_patch_has_a_whole_path() {
    let (run, _) = finished_run(reply("a + b"));
    let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .current_dir(&run.root)
        .args([
            "show",
            "exact",
            "--state",
            "state",
            "--evidence",
            "evidence",
        ])
        .output()
        .expect("molly-core show");
    let (_, warning) = streams(&output);
    let path = warning.strip_prefix(WARNING).expect("the line").trim_end();
    assert!(PathBuf::from(path).is_absolute(), "{path}");
    assert_raw(&std::fs::read_to_string(path).expect("the exact patch"));
    let _ = std::fs::remove_dir_all(&run.root);
}

/// The journal always has the exact patch, the file beside it can be gone or changed.
#[test]
fn without_the_exact_file_the_line_names_the_journal() {
    let (run, _) = finished_run(reply("a + b"));
    let journal = run.state().join("journal.jsonl");
    let expected = format!(
        "{WARNING}result.diff of the last \"verify\" result in {}\n",
        journal.display()
    );
    std::fs::write(checked_diff(&run), "another patch").expect("change");
    assert_eq!(warnings(&run), [&expected; 3].map(String::clone));
    std::fs::remove_dir_all(run.state().join("work")).expect("work");
    assert_eq!(warnings(&run), [&expected; 3].map(String::clone));
    let _ = std::fs::remove_dir_all(&run.root);
}

#[test]
fn without_evidence_there_is_nothing_to_say() {
    let (run, _) = finished_run(reply("a + b"));
    std::fs::remove_file(evidence(&run)).expect("candidate.diff");
    assert_eq!(warnings(&run), [""; 3].map(str::to_owned));
    std::fs::remove_dir_all(run.root.join("evidence")).expect("evidence");
    assert_eq!(warnings(&run), [""; 3].map(str::to_owned));
    let _ = std::fs::remove_dir_all(&run.root);
}

/// The evidence of an earlier version is not cleaned, so its patch is the exact one, also
/// when there is a secret in it.
#[test]
fn an_old_bundle_with_the_exact_patch_is_not_warned_about() {
    let (run, _) = finished_run(reply("a + b"));
    std::fs::copy(checked_diff(&run), evidence(&run)).expect("the raw patch");
    assert_eq!(warnings(&run), [""; 3].map(str::to_owned));
    let _ = std::fs::remove_dir_all(&run.root);

    let old = fixtures().join("../old-layout");
    let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .args(["show", "old-repaired", "--state"])
        .arg(old.join("state"))
        .arg("--evidence")
        .arg(old.join("evidence"))
        .output()
        .expect("molly-core show");
    assert!(output.status.success());
    assert_eq!(streams(&output).1, "");
}
