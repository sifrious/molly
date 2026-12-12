//! The place where one process works on a run: its own checkout of the frozen base, the
//! diff of what the model wrote there, and the call of the verifier.

use std::os::unix::fs::PermissionsExt as _;

use super::*;
use crate::command::Command as Step;
use crate::testing::{self, Dir};

/// A run directory whose base is frozen, as the process with this epoch finds it.
fn workspace(dir: &Dir, epoch: u64) -> Workspace {
    let trusted = dir.0.join("work/trusted-e1");
    let base = if trusted.is_dir() {
        git(&trusted, &["rev-parse", "HEAD"])
            .expect("base")
            .trim()
            .to_owned()
    } else {
        materialize(&testing::fixture().join("calc"), &trusted).expect("base")
    };
    Workspace {
        dir: dir.0.clone(),
        trusted,
        base,
        epoch,
    }
}

fn check() -> Step {
    Step::Verify {
        attempt: 2,
        diff_sha256: "ab".repeat(32),
    }
}

/// A program in place of the verifier that prints its arguments as a verdict.
fn verifier(dir: &Dir) -> PathBuf {
    let path = dir.0.join("verifier.sh");
    std::fs::write(
        &path,
        "#!/bin/sh\nprintf '{\"outcome\": \"PASS\", \"arguments\": \"%s\"}' \"$*\"\n",
    )
    .expect("script");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("mode");
    path
}

#[test]
fn every_process_has_a_checkout_of_its_own() {
    let dir = Dir::new("checkout");
    let (first, second) = (workspace(&dir, 1), workspace(&dir, 2));
    assert_eq!(first.candidate(), dir.0.join("work/candidate-e1"));
    assert_eq!(second.candidate(), dir.0.join("work/candidate-e2"));
    first.check_out().expect("checkout");
    second.check_out().expect("checkout");

    std::fs::write(first.candidate().join("src/lib.rs"), "half a wr").expect("write");
    let clean = std::fs::read_to_string(second.candidate().join("src/lib.rs")).expect("file");
    assert!(clean.contains("pub fn add"));
}

#[test]
fn a_checkout_that_is_there_is_kept() {
    let dir = Dir::new("kept");
    let workspace = workspace(&dir, 1);
    workspace.check_out().expect("checkout");
    let note = workspace.candidate().join("note");
    std::fs::write(&note, "x").expect("write");
    workspace.check_out().expect("again");
    assert!(note.is_file());
}

#[test]
fn the_diff_is_against_the_frozen_base() {
    let dir = Dir::new("diff");
    let workspace = workspace(&dir, 1);
    workspace.check_out().expect("checkout");
    let diff = workspace
        .apply("src/lib.rs", "pub fn one() {}\n")
        .expect("diff");
    assert!(diff.contains("+pub fn one() {}"), "{diff}");

    // The second attempt starts from the base too, not from the first one.
    let diff = workspace
        .apply("src/lib.rs", "pub fn two() {}\n")
        .expect("diff");
    assert!(diff.contains("+pub fn two() {}"), "{diff}");
    assert!(!diff.contains("pub fn one"), "{diff}");

    let unchanged = std::fs::read_to_string(workspace.trusted.join("src/lib.rs")).expect("file");
    assert_eq!(workspace.apply("src/lib.rs", &unchanged).expect("diff"), "");
}

#[test]
fn code_that_cannot_be_written_is_an_error() {
    let dir = Dir::new("unwritable");
    let workspace = workspace(&dir, 1);
    workspace.check_out().expect("checkout");
    let error = workspace
        .apply("no/such/dir.rs", "x")
        .expect_err("no directory");
    assert!(
        error.to_string().starts_with("write candidate: "),
        "{error}"
    );
}

#[test]
fn the_verifier_gets_the_trusted_copy_the_base_and_the_diff() {
    let dir = Dir::new("verifier");
    let workspace = workspace(&dir, 3);
    let mut options = testing::options(&dir.0);
    options.verifier = verifier(&dir);
    let verdict = workspace
        .verify(&options, &check(), "the diff")
        .expect("verdict");
    assert_eq!(verdict["outcome"], "PASS");

    // The directory of this process: an older process may still be writing to its own.
    let out = dir.0.join("work/verify-002-e3");
    assert_eq!(
        std::fs::read_to_string(out.join("candidate.diff")).expect("diff"),
        "the diff"
    );
    let base = &workspace.base;
    assert_eq!(
        verdict["arguments"],
        format!(
            "verify --repo {} --base {base} --candidate-base {base} --task {} --diff {} --out {}",
            workspace.trusted.display(),
            dir.0.join("task.json").display(),
            out.join("candidate.diff").display(),
            out.display()
        )
    );
}

#[test]
fn a_verifier_that_does_not_run_is_not_a_verdict_about_the_diff() {
    let dir = Dir::new("no-verifier");
    let workspace = workspace(&dir, 1);
    let mut options = testing::options(&dir.0);
    options.verifier = dir.0.join("missing");
    let verdict = workspace.verify(&options, &check(), "d").expect("verdict");
    assert_eq!(verdict["outcome"], "NOT_RUN");
    let blocker = verdict["blockers"][0].as_str().expect("blocker");
    assert!(blocker.starts_with("verifier_unavailable: "), "{blocker}");

    options.verifier = PathBuf::from("/usr/bin/true");
    let verdict = workspace.verify(&options, &check(), "d").expect("verdict");
    assert_eq!(
        verdict,
        json!({"outcome": "NOT_RUN", "blockers": ["verifier_output_unreadable"]})
    );
}

#[test]
fn removing_the_checkout_leaves_the_trusted_copy() {
    let dir = Dir::new("removed");
    let workspace = workspace(&dir, 1);
    workspace.check_out().expect("checkout");
    workspace.remove();
    assert!(!workspace.candidate().exists());
    assert!(workspace.trusted.join("src/lib.rs").is_file());
    workspace.remove();
}
