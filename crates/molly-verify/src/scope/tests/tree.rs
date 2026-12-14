//! What the checks of the scope get from Git and from the disk.

use std::fs::Permissions;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::process::Command;

use crate::checkout::Checkout;
use crate::git;
use crate::outcome::Stop;
use crate::scope::{numstat_paths, protected_changes, tree_scope};
use crate::testing::{Repository, write};
use crate::{Outcome, Request};

/// Git writes a name with an umlaut in quotes, unless it is asked not to.
#[test]
fn a_protected_file_with_an_umlaut_in_its_name_is_compared_too() {
    let file = "tests/\u{dc}berTest.php";
    let mut repository = Repository::new("umlaut", &[(file, "as it was"), ("a.php", "a")]);
    repository.task.protected = vec!["tests/**".to_owned()];
    repository.request(|request| {
        let workspace = Checkout::new(request, "workspace").expect("a workspace");
        assert_eq!(protected_changes(request, workspace.path()), Ok(1));
        write(&workspace.path().join(file), "altered");
        assert_eq!(
            protected_changes(request, workspace.path()),
            Err(Stop::fail(vec![format!("protected_changed: {file}")]))
        );
    });
}

/// A commit that no repository has.
const NOWHERE: &str = "0123456789012345678901234567890123456789";

/// The check stopped because Git gave `step` no answer, and it says so about nothing else.
fn not_run<T: std::fmt::Debug>(result: Result<T, Stop>, step: &str) {
    let stop = result.expect_err(step);
    assert_eq!(stop.outcome, Outcome::NotRun, "{stop:?}");
    assert_eq!(stop.blockers.len(), 1, "{stop:?}");
    let error = stop.blockers[0].strip_prefix(step).expect("the step");
    assert!(error.len() > ": ".len(), "{stop:?}");
}

/// Nothing here is the fault of a candidate.
#[test]
fn a_tree_that_git_says_nothing_about_gives_no_verdict() {
    let repository = Repository::new("no-answer", &[("a.php", "a")]);
    repository.request(|request| {
        not_run(tree_scope(request, request.scratch), "git_add");

        let workspace = Checkout::new(request, "workspace").expect("a workspace");
        let other = Request {
            frozen_base: NOWHERE,
            ..request.clone()
        };
        not_run(tree_scope(&other, workspace.path()), "diff_raw");
        let other = Request {
            repo: request.scratch,
            ..request.clone()
        };
        not_run(tree_scope(&other, workspace.path()), "ls_tree");

        let closed = workspace.path().join("closed");
        std::fs::create_dir(&closed).expect("a directory");
        let mode = |mode| std::fs::set_permissions(&closed, Permissions::from_mode(mode));
        mode(0o000).expect("nobody reads it");
        let result = tree_scope(request, workspace.path());
        mode(0o755).expect("it can be deleted");
        assert_eq!(result, Err(Stop::not_run("tree_unreadable", "closed")));
    });
}

#[test]
fn protected_files_that_git_does_not_show_are_neither_changed_nor_unchanged() {
    let files = [("tests/a.php", "a"), ("tests/b.php", "b")];
    let mut repository = Repository::new("no-show", &files);
    repository.task.protected = vec!["tests/**".to_owned()];
    repository.request(|request| {
        let other = Request {
            frozen_base: NOWHERE,
            ..request.clone()
        };
        not_run(protected_changes(&other, request.scratch), "ls_tree");

        let workspace = Checkout::new(request, "workspace").expect("a workspace");
        let name = git(request.repo, &["rev-parse", "HEAD:tests/a.php"]).expect("a name");
        let (directory, file) = name.trim().split_at(2);
        let objects = request.repo.join(".git/objects");
        std::fs::remove_file(objects.join(directory).join(file)).expect("the object");
        not_run(protected_changes(request, workspace.path()), "show");

        // What was found decides, and the rest of the answer stays away.
        write(&workspace.path().join("tests/b.php"), "altered");
        assert_eq!(
            protected_changes(request, workspace.path()),
            Err(Stop::fail(vec!["protected_changed: tests/b.php".into()]))
        );
    });
}

/// The candidate did not make it, so there is nothing to repair. The verifier does not follow a
/// link, so it has no other answer either.
#[test]
fn a_link_of_the_base_gives_no_verdict_and_a_link_of_the_candidate_is_refused() {
    // Git ignores `new`, and the check sees it anyway.
    let files = [("a.php", "a"), (".gitignore", "/new\n")];
    let mut repository = Repository::new("links", &files);
    symlink("..", repository.path().join("up")).expect("a link");
    repository.base = repository.commit(&[]);
    let allowed = ["a.php", "up", "new"];
    repository.task.authorized_files = allowed.map(str::to_owned).to_vec();

    repository.request(|request| {
        let workspace = Checkout::new(request, "workspace").expect("a workspace");
        let at = |name: &str| workspace.path().join(name);
        let scope = || tree_scope(request, workspace.path());
        write(&at("a.php"), "b");
        assert_eq!(scope(), Err(Stop::not_run("symlink_in_base", "up")));

        symlink("..", at("new")).expect("a link");
        let refused = |path: &str| {
            let mode = format!("mode_refused: symlink 120000 {path}");
            Err(Stop::fail(vec![mode, format!("symlink: {path}")]))
        };
        assert_eq!(scope(), refused("new"));
        std::fs::remove_file(at("new")).expect("remove");

        std::fs::remove_file(at("up")).expect("remove");
        symlink("/etc", at("up")).expect("a link");
        assert_eq!(scope(), refused("up"));

        // The task may write this path, so the candidate may take the link away.
        std::fs::remove_file(at("up")).expect("remove");
        assert_eq!(scope(), Ok(vec!["a.php".to_owned(), "up".to_owned()]));
    });
}

/// Names that Git writes in quotes, and one with a space. In the second name the letter with the
/// dots is two characters, as a commit from another computer can have it.
const NAMES: [&str; 5] = [
    "docs/gr\u{fc}n.md",
    "docs/mu\u{308}de.md",
    "docs/a b.md",
    "docs/a\"b.md",
    "docs/a\nb.md",
];

#[test]
fn a_file_of_the_base_is_in_scope_whatever_its_name() {
    let mut repository = Repository::new("names", &[("a.php", "a")]);
    repository.base = repository.commit(&NAMES.map(|name| (name, "as it was")));
    repository.task.authorized_files = vec!["a.php".to_owned()];
    repository.request(|request| {
        let workspace = Checkout::new(request, "workspace").expect("a workspace");
        write(&workspace.path().join("a.php"), "b");
        assert_eq!(
            tree_scope(request, workspace.path()),
            Ok(vec!["a.php".to_owned()])
        );
    });
}

#[test]
fn a_file_that_the_base_does_not_have_is_refused_whatever_its_name() {
    for name in NAMES {
        let repository = Repository::new("stray", &[("a.php", "a")]);
        repository.request(|request| {
            let workspace = Checkout::new(request, "workspace").expect("a workspace");
            write(&workspace.path().join(name), "new");
            assert_eq!(
                tree_scope(request, workspace.path()),
                Err(Stop::fail(vec![format!("unauthorized_path: {name}")]))
            );
        });
    }
}

#[test]
fn a_text_that_git_finds_no_patch_in_does_not_apply() {
    let repository = Repository::new("no-patch", &[("a.php", "a")]);
    let patch = repository.scratch().join("patch");
    write(&patch, "hello\n");
    let why = numstat_paths(&repository.path(), &patch.to_string_lossy()).expect_err("no patch");
    assert_eq!(why.blockers.len(), 1);
    assert!(
        why.blockers[0].starts_with("does_not_apply: error: "),
        "{why:?}"
    );
}

/// The old name is in the tree that [`tree_scope`] looks at, not here.
#[test]
fn git_names_the_new_path_of_a_move_and_every_other_path() {
    let repository = Repository::new("moves", &[("a.php", "a\n"), ("b.php", "b\n")]);
    let patch = repository.scratch().join("patch");
    let moved = "diff --git a/a.php b/d e.php\nsimilarity index 100%\nrename from a.php\nrename to d e.php\n";
    let written = "diff --git a/b.php b/b.php\n--- a/b.php\n+++ b/b.php\n@@ -1 +1 @@\n-b\n+c\n";
    write(&patch, &format!("{moved}{written}"));
    assert_eq!(
        numstat_paths(&repository.path(), &patch.to_string_lossy()),
        Ok(vec!["d e.php".to_owned(), "b.php".to_owned()])
    );
}

/// Git says nothing about a pipe, or about anything below a name like its own. A look at the disk
/// finds both.
#[test]
fn what_git_does_not_report_is_refused_too() {
    let repository = Repository::new("unreported", &[("a.php", "a")]);
    repository.request(|request| {
        let workspace = Checkout::new(request, "workspace").expect("a workspace");
        let hidden = workspace.path().join("sub/.git/config");
        write(&hidden, "");
        assert_eq!(
            tree_scope(request, workspace.path()),
            Err(Stop::fail(vec![
                "unauthorized_path: sub/.git/config".to_owned()
            ]))
        );

        std::fs::remove_file(&hidden).expect("remove");
        let pipe = workspace.path().join("sub/pipe");
        assert!(
            Command::new("mkfifo")
                .arg(&pipe)
                .status()
                .is_ok_and(|status| status.success())
        );
        assert_eq!(
            tree_scope(request, workspace.path()),
            Err(Stop::fail(vec!["non_regular_file: sub/pipe".to_owned()]))
        );
    });
}
