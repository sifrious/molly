//! The checks that a candidate for PHP goes through, from the diff to the verdict.

use serde_json::Value;

use crate::testing::{PROGRAM, Repository};
use crate::{Outcome, Request, Verdict, git, verify};

const RIGHT: &str = "outcome() { :; }\n";

/// A repository with a protected PHP test and a program that runs it.
fn repository(label: &str, command: &str) -> Repository {
    let mut repository = Repository::new(
        label,
        &[
            (".gitignore", "/vendor/\n"),
            ("src/code.sh", "outcome() { echo failure; }\n"),
            ("tests/ATest.php", "A one\n"),
        ],
    );
    repository.task.protected = vec!["tests/**".to_owned()];
    repository.task.authorized_files = vec!["src/code.sh".to_owned()];
    repository.command(command);
    repository
}

/// The verdict about a candidate that writes these files.
fn verdict(repository: &Repository, files: &[(&str, &str)]) -> Verdict {
    let diff = repository.diff(files);
    repository.program("vendor/bin/pest", PROGRAM);
    let verdict = repository.request(|request| {
        verify(&Request {
            diff: diff.as_bytes(),
            ..request.clone()
        })
    });
    let left = git(&repository.path(), &["worktree", "list"]).expect("a list");
    assert_eq!(left.lines().count(), 1, "{left}");
    assert!(!repository.scratch().join("workspace").exists());
    verdict
}

fn checks(verdict: &Verdict) -> Vec<&str> {
    verdict
        .checks
        .iter()
        .filter_map(|check| check["check"].as_str())
        .collect()
}

/// The checks of every task, before the first command runs.
const BEFORE: [&str; 8] = [
    "non_empty_diff",
    "frozen_base",
    "write_scope",
    "fresh_workspace",
    "write_scope_numstat",
    "apply",
    "write_scope_tree",
    "protected_integrity",
];

/// The checks before the first command: [`BEFORE`], and `path_dirs` when the tool settings of
/// these tests name a directory (they name `php`'s).
fn before() -> Vec<&'static str> {
    let mut checks = BEFORE.to_vec();
    if !crate::testing::tools().path_dirs.is_empty() {
        checks.push("path_dirs");
    }
    checks
}

/// The packages come into the workspace after the last look at its files. So none of them
/// counts as a file of the candidate.
#[test]
fn a_candidate_for_php_goes_through_every_check() {
    if !crate::testing::has_php() {
        return;
    }
    let repository = repository("verify-php", "vendor/bin/pest tests");

    let right = verdict(&repository, &[("src/code.sh", RIGHT)]);

    assert_eq!(right.outcome, Outcome::Pass, "{:?}", right.blockers);
    let expected = [&before()[..], &["vendor", "protected_tests", "commands"]].concat();
    assert_eq!(checks(&right), expected);
    assert_eq!(right.commands.len(), 1);
}

#[test]
fn a_task_without_php_has_the_checks_that_it_always_had() {
    let repository = repository("verify-other", "git --version");

    let other = verdict(&repository, &[("src/code.sh", RIGHT)]);

    assert_eq!(other.outcome, Outcome::ReviewRequired);
    assert_eq!(checks(&other), [&before()[..], &["commands"]].concat());
    assert_eq!(other.commands.len(), 1);
}

/// The program that reports about the tests is a file in `vendor/`.
#[test]
fn a_candidate_cannot_bring_a_vendor_of_its_own() {
    let mut repository = repository("verify-vendor", "vendor/bin/pest tests");
    let file = "vendor/bin/pest";
    repository.task.authorized_files.push(file.to_owned());

    let own = verdict(&repository, &[("src/code.sh", RIGHT), (file, "exit 0")]);

    assert_eq!(own.outcome, Outcome::Fail);
    assert_eq!(own.blockers, ["build_control_path: vendor/bin/pest"]);
    assert_eq!(own.commands, Vec::<Value>::new());
}

#[test]
fn a_base_that_git_does_not_have_gives_no_workspace() {
    let mut repository = repository("verify-base", "vendor/bin/pest tests");
    let diff = repository.diff(&[("src/code.sh", RIGHT)]);
    repository.base = "0123456789012345678901234567890123456789".to_owned();

    let missing = repository.request(|request| {
        verify(&Request {
            diff: diff.as_bytes(),
            ..request.clone()
        })
    });

    assert_eq!(missing.outcome, Outcome::NotRun);
    assert!(missing.blockers[0].starts_with("workspace_unavailable: "));
    assert_eq!(checks(&missing), BEFORE[..4]);
}
