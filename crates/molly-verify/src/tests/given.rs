//! The repository that the verifier is given. It has the frozen base and `vendor/`, and nothing
//! else of it has a say.

use crate::checkout::Checkout;
use crate::testing::{PROGRAM, Repository, files, write};
use crate::{Outcome, Request, Run, Verdict, apply, git, verify};

/// A repository with a protected test that needs other code in `src/code.sh`.
fn repository(label: &str) -> Repository {
    let mut repository = Repository::new(
        label,
        &[
            (".gitattributes", "* filter=x\n"),
            (".gitignore", "/vendor/\n"),
            ("src/code.sh", "outcome() { echo failure; }\n"),
            ("tests/ATest.php", "A one\n"),
        ],
    );
    repository.task.protected = vec!["tests/**".to_owned()];
    repository.task.authorized_files = vec!["src/code.sh".to_owned()];
    repository.command("vendor/bin/pest tests");
    repository
}

/// The verdict about a diff that was made from the revision `base`.
fn verdict(repository: &Repository, base: &str, diff: &str) -> Verdict {
    repository.request(|request| {
        verify(&Request {
            diff: diff.as_bytes(),
            frozen_base: base,
            candidate_base: base,
            ..request.clone()
        })
    })
}

/// Each of these settings starts a program, or changes what Git writes into a file. With the
/// filter the wrong code would be right.
#[test]
fn a_setting_of_the_given_repository_starts_nothing_and_changes_no_verdict() {
    if !crate::testing::has_php() {
        return;
    }
    let repository = repository("given-settings");
    let right = repository.diff(&[("src/code.sh", "outcome() { :; }\n")]);
    let wrong = repository.diff(&[("src/code.sh", "outcome() { echo error; }\n")]);
    repository.program("vendor/bin/pest", PROGRAM);
    let started = repository.path().join("vendor/started");
    let program = |then: &str| format!("touch '{}'; {then}", started.display());
    for (name, value) in [
        (
            "filter.x.smudge",
            program("sed 's/echo [a-z]*/:/'").as_str(),
        ),
        ("filter.x.clean", &program("cat")),
        ("filter.x.required", "true"),
        ("core.fsmonitor", &program("false")),
        ("core.autocrlf", "true"),
        ("diff.external", &program("true")),
        ("core.worktree", "/nowhere"),
    ] {
        git(&repository.path(), &["config", name, value]).expect("a setting");
    }
    write(
        &repository.path().join(".git/info/attributes"),
        "* filter=x eol=crlf\n",
    );
    let before = files(&repository.path());

    for (diff, outcome) in [(&right, Outcome::Pass), (&wrong, Outcome::Fail)] {
        let verdict = verdict(&repository, &repository.base, diff);
        assert_eq!(verdict.outcome, outcome, "{:?}", verdict.blockers);
        assert_eq!(verdict.commands.len(), 1);
        std::fs::remove_dir_all(repository.scratch()).expect("the next one needs a new one");
    }
    assert!(!started.exists());
    assert!(files(&repository.path()) == before, "nothing is written");
}

/// What the verdict calls the base stays the name that the caller gave.
#[test]
fn a_base_can_have_the_name_of_a_branch() {
    if !crate::testing::has_php() {
        return;
    }
    let repository = repository("given-branch");
    let diff = repository.diff(&[("src/code.sh", "outcome() { :; }\n")]);
    repository.program("vendor/bin/pest", PROGRAM);

    let verdict = verdict(&repository, "main", &diff);

    assert_eq!(verdict.outcome, Outcome::Pass, "{:?}", verdict.blockers);
    assert_eq!(verdict.checks[1]["detail"], "main");
}

/// The copy of the base has every object, so only a Git that fails in between leads here. The
/// patch is right and in its scope, and still no command may run.
#[test]
fn a_patch_goes_no_further_when_nobody_can_compare_a_protected_file() {
    let repository = repository("given-compare");
    let diff = repository.diff(&[("src/code.sh", "outcome() { :; }\n")]);
    repository.request(|request| {
        let request = Request {
            diff: diff.as_bytes(),
            ..request.clone()
        };
        let workspace = Checkout::new(&request, "workspace").expect("a workspace");
        let mut run = Run::new();
        // An object without a byte in it. Git would write one that is missing again.
        let object = repository.object("tests/ATest.php").1;
        std::fs::remove_file(&object).expect("the object");
        write(&object, "");

        let (check, stop) = apply(&request, workspace.path(), &mut run).expect_err("no answer");

        assert_eq!(check, "protected_integrity");
        assert_eq!(stop.outcome, Outcome::NotRun);
        assert!(stop.blockers[0].starts_with("show: "), "{stop:?}");
    });
}
