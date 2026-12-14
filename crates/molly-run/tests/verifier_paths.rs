//! The files that a patch touches are the ones that Git finds in it, whatever its text says and
//! whatever their names are.

mod calc;

use std::path::Path;

use calc::{Repo, blockers, set_add, task};
use molly_verify::{Outcome, git};

/// Names that a split at a space or a line break cuts, names that Git writes in quotes, and a
/// letter with dots as one character and as two.
const NAMES: [&str; 7] = [
    "docs/a b.md",
    "docs/a b/a b.md",
    "docs/gr\u{fc}n.md",
    "docs/mu\u{308}de.md",
    "docs/a\"b.md",
    "docs/a\nb.md",
    "docs/a\\b.md",
];

/// A repository whose base has a file for each of the names.
fn with_names(label: &str) -> Repo {
    let mut repo = Repo::new(label);
    for name in NAMES {
        let path = repo.trusted.join(name);
        std::fs::create_dir_all(path.parent().expect("a directory")).expect("mkdir");
        std::fs::write(path, "as it was\n").expect("write");
    }
    git(&repo.trusted, &["add", "-A"]).expect("add");
    let who = ["-c", "user.name=x", "-c", "user.email=x@localhost"];
    let commit = ["commit", "-q", "--no-gpg-sign", "-m", "names"];
    git(&repo.trusted, &[&who[..], &commit[..]].concat()).expect("commit");
    let base = git(&repo.trusted, &["rev-parse", "HEAD"]).expect("head");
    repo.base = base.trim().to_owned();
    repo
}

#[test]
fn a_right_patch_passes_whatever_the_names_of_the_files_are() {
    let repo = with_names("p-names");
    let mut task = task();
    let beside = repo.verify_task(&repo.candidate(|work| set_add(work, "a + b")), &task);
    assert_eq!(beside.outcome, Outcome::Pass, "{}", blockers(&beside));

    let diff = repo.candidate(|work| {
        set_add(work, "a + b");
        for name in NAMES {
            std::fs::write(work.join(name), "new\n").expect("write");
        }
    });
    task.authorized_files.extend(NAMES.map(str::to_owned));
    let changed = repo.verify_task(&diff, &task);
    assert_eq!(changed.outcome, Outcome::Pass, "{}", blockers(&changed));
}

#[test]
fn a_file_that_the_patch_may_not_change_is_named_as_it_is() {
    let repo = with_names("p-refused");
    for name in NAMES {
        let diff = repo.candidate(|work| {
            set_add(work, "a + b");
            std::fs::write(work.join(name), "new\n").expect("write");
        });
        let refused = repo.verify(&diff);
        assert_eq!(refused.outcome, Outcome::Fail);
        assert_eq!(refused.blockers, [format!("unauthorized_path: {name}")]);

        let mut task = task();
        task.protected.push("docs/**".to_owned());
        let refused = repo.verify_task(&diff, &task);
        assert_eq!(refused.outcome, Outcome::Fail);
        assert_eq!(refused.blockers, [format!("protected_path: {name}")]);
    }
}

/// The text of each patch says something else than what Git does with it, or the patch leaves the
/// repository. No command runs.
#[test]
fn a_patch_that_hides_what_it_touches_is_refused_with_the_path() {
    let repo = Repo::new("p-hostile");
    let mut task = task();
    task.authorized_files.push("src/moved.rs".to_owned());
    let candidate = |edit: fn(&Path)| String::from_utf8(repo.candidate(edit)).expect("text");
    let changed = candidate(|work| {
        let test = work.join("tests/arith.rs");
        let text = std::fs::read_to_string(&test).expect("the test");
        std::fs::write(test, format!("{text}// changed\n")).expect("write");
    });
    let hunk = &changed[changed.find("@@").expect("a hunk")..];
    let deleted = candidate(|work| {
        std::fs::remove_file(work.join("tests/arith.rs")).expect("remove");
    });

    for (name, patch, blocker) in [
        (
            "a protected file that moves to a file that the patch may write",
            "diff --git a/tests/arith.rs b/src/moved.rs\nsimilarity index 100%\nrename from tests/arith.rs\nrename to src/moved.rs\n".to_owned(),
            "protected_path: tests/arith.rs",
        ),
        (
            "the same, without saying that it is a move",
            format!("diff --git a/src/moved.rs b/src/moved.rs\n--- a/tests/arith.rs\n+++ b/src/moved.rs\n{hunk}"),
            "protected_path: tests/arith.rs",
        ),
        (
            "a copy of a protected file",
            "diff --git a/tests/arith.rs b/src/other.rs\nsimilarity index 100%\ncopy from tests/arith.rs\ncopy to src/other.rs\n".to_owned(),
            "unauthorized_path: src/other.rs",
        ),
        (
            "a header that names another file",
            format!("diff --git a/src/lib.rs b/src/lib.rs\n--- a/tests/arith.rs\n+++ b/tests/arith.rs\n{hunk}"),
            "protected_path: tests/arith.rs",
        ),
        (
            "two names of which the first one is right",
            format!("diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/tests/arith.rs\n{hunk}"),
            "protected_path: tests/arith.rs",
        ),
        (
            "no header",
            format!("--- a/tests/arith.rs\n+++ b/tests/arith.rs\n{hunk}"),
            "protected_path: tests/arith.rs",
        ),
        ("a deleted file", deleted, "protected_path: tests/arith.rs"),
        (
            "only a mode",
            "diff --git a/tests/arith.rs b/tests/arith.rs\nold mode 100644\nnew mode 100755\n".to_owned(),
            "protected_path: tests/arith.rs",
        ),
        ("above", new_file("../out.rs"), "path_escape: ../out.rs"),
        ("absolute", new_file("/tmp/out.rs"), "path_escape: /tmp/out.rs"),
        (
            "up and down",
            new_file("src/../tests/new.rs"),
            "path_escape: src/../tests/new.rs",
        ),
        (
            "a hook",
            new_file(".git/hooks/pre-commit"),
            "build_control_path: .git/hooks/pre-commit",
        ),
    ] {
        let verdict = repo.verify_task(patch.as_bytes(), &task);
        let why = blockers(&verdict);
        assert_eq!(verdict.outcome, Outcome::Fail, "{name}: {why}");
        assert!(verdict.blockers.iter().any(|b| b == blocker), "{name}: {why}");
        // Git names only the new file of a move. The old one shows when the patch is applied.
        let step = match patch.contains(" b/src/moved.rs\n") {
            true => "write_scope_tree",
            false => "write_scope_numstat",
        };
        let last = verdict.checks.last().expect("a check");
        assert_eq!(last["check"], step, "{name}: {last}");
        assert!(verdict.commands.is_empty(), "{name}");
    }
}

/// The text of a patch says that it makes a link or holds bytes. Nothing is checked out for it.
#[test]
fn a_patch_for_a_link_or_for_bytes_is_refused_before_there_is_a_workspace() {
    let repo = Repo::new("p-modes");
    let link = new_file("src/lib.rs").replace("100644", "120000");
    let bytes =
        "diff --git a/src/lib.rs b/src/lib.rs\nGIT binary patch\nliteral 0\nHcmV?d00001\n\n";
    for (patch, blocker) in [
        (
            link.as_str(),
            "mode_refused: symlink 120000 (new file mode 120000)",
        ),
        (bytes, "binary_patch"),
    ] {
        let verdict = repo.verify(patch.as_bytes());
        assert_eq!(verdict.outcome, Outcome::Fail);
        assert_eq!(verdict.blockers, [blocker]);
        let last = verdict.checks.last().expect("a check");
        assert_eq!(last["check"], "write_scope", "{last}");
    }
}

/// A patch that makes one new file.
fn new_file(path: &str) -> String {
    format!(
        "diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1 @@\n+text\n"
    )
}
