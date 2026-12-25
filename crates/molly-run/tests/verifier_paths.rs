//! The files that a patch touches are the ones that Git finds in it, whatever its text says and
//! whatever their names are.

mod calc;

use std::path::Path;

use calc::{Repo, blockers, set_add, task};
use molly_verify::{Outcome, Task, git};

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
    with(label, |trusted| {
        for name in NAMES {
            let path = trusted.join(name);
            std::fs::create_dir_all(path.parent().expect("a directory")).expect("mkdir");
            std::fs::write(path, "as it was\n").expect("write");
        }
    })
}

/// A repository whose base has what `add` writes.
fn with(label: &str, add: impl FnOnce(&Path)) -> Repo {
    let mut repo = Repo::new(label);
    add(&repo.trusted);
    git(&repo.trusted, &["add", "-A"]).expect("add");
    let who = ["-c", "user.name=x", "-c", "user.email=x@localhost"];
    let commit = ["commit", "-q", "--no-gpg-sign", "-m", "more"];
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

/// The task may write every file that the patches about links name, so only the link is wrong.
fn link_task() -> Task {
    let mut task = task();
    let more = [
        "src/x.rs",
        "src/l",
        "src/l/out.rs",
        "src/L/out.rs",
        "src/l/arith.rs",
        "src/up",
        "src/up/out.rs",
    ];
    task.authorized_files.extend(more.map(str::to_owned));
    task
}

/// The step that refuses a patch, and why. No command has run, and the patch has written nothing
/// outside of the workspace, which is gone by now.
fn refused(repo: &Repo, name: &str, patch: &str) -> (String, String) {
    let verdict = repo.verify_task(patch.as_bytes(), &link_task());
    assert_eq!(verdict.outcome, Outcome::Fail, "{name}");
    assert!(verdict.commands.is_empty(), "{name}");
    assert!(!has(&repo.root, "out.rs"), "{name}");
    let last = verdict.checks.last().expect("a check");
    let step = last["check"].as_str().expect("a name").to_owned();
    (step, verdict.blockers[0].clone())
}

/// Whether there is an entry with this name anywhere below a directory.
fn has(directory: &Path, name: &str) -> bool {
    let entries = std::fs::read_dir(directory).expect("a directory");
    entries.flatten().any(|entry| {
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        entry.file_name() == name || is_dir && has(&entry.path(), name)
    })
}

/// A patch that makes one entry without a line break at its end, as a link is written. `header`
/// is the name in its first line, and `mode` the line below that.
fn entry(header: &str, path: &str, mode: &str, text: &str) -> String {
    format!(
        "diff --git a/{header} b/{header}\n{mode}\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1 @@\n+{text}\n\\ No newline at end of file\n"
    )
}

const LINK: &str = "new file mode 120000";

/// Whatever the header says, and whatever else the patch does.
#[test]
fn a_patch_that_makes_a_link_is_refused_for_its_mode() {
    let repo = Repo::new("p-links");
    let source = std::fs::read_to_string(repo.trusted.join("src/lib.rs")).expect("lib.rs");
    let lines = source.lines().count();
    let gone: String = source.lines().map(|line| format!("-{line}\n")).collect();
    let delete = format!(
        "diff --git a/src/lib.rs b/src/lib.rs\ndeleted file mode 100644\n--- a/src/lib.rs\n+++ /dev/null\n@@ -1,{lines} +0,0 @@\n{gone}"
    );
    let change = format!(
        "diff --git a/src/lib.rs b/src/lib.rs\nold mode 100644\nnew mode 120000\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,{lines} +1 @@\n{gone}+../tests/arith.rs\n\\ No newline at end of file\n"
    );
    let link = entry("src/l", "src/l", LINK, "../..");
    let file = new_file("src/l/out.rs");

    for (name, patch, line) in [
        (
            "an authorized path, and the header names another",
            entry("src/lib.rs", "src/x.rs", LINK, "../tests/arith.rs"),
            LINK,
        ),
        (
            "a protected path, and the header names another",
            entry("src/lib.rs", "tests/arith.rs", LINK, "../src/lib.rs"),
            LINK,
        ),
        ("a file through the link", format!("{link}{file}"), LINK),
        ("the file before the link", format!("{file}{link}"), LINK),
        (
            "a disk that does not look at the case of a letter",
            format!("{link}{}", new_file("src/L/out.rs")),
            LINK,
        ),
        (
            "a protected file through the link",
            entry("src/l", "src/l", LINK, "../tests") + &new_file("src/l/arith.rs"),
            LINK,
        ),
        (
            "the authorized file is deleted and made again",
            delete + &entry("src/lib.rs", "src/lib.rs", LINK, "../tests/arith.rs"),
            LINK,
        ),
        (
            "the authorized file changes its mode",
            change,
            "new mode 120000",
        ),
    ] {
        let why = format!("mode_refused: symlink 120000 ({line})");
        assert_eq!(refused(&repo, name, &patch), ("write_scope".into(), why));
    }
}

/// Git takes more than one way to write a mode, and makes a link for each of these.
#[test]
fn a_mode_that_git_reads_as_a_link_is_refused_however_it_is_written() {
    let repo = Repo::new("p-mode-lines");
    for line in [
        "new file mode  120000",
        "new file mode \t120000",
        "new file mode \u{c}120000",
        "new file mode 0120000",
        "new file mode +120000",
        "new file mode 120000 x",
        "new file mode 120000\r",
        "new file mode 100644\nnew file mode 120000",
    ] {
        let patch = entry("src/x.rs", "src/x.rs", line, "../tests/arith.rs");
        repo.candidate(|work| {
            let file = repo.root.join("patch");
            std::fs::write(&file, &patch).expect("write");
            git(work, &["apply", &file.to_string_lossy()]).expect("Git takes it");
            assert!(work.join("src/x.rs").is_symlink(), "{line:?}");
        });
        let (step, why) = refused(&repo, line, &patch);
        assert_eq!(step, "write_scope", "{line:?}");
        assert!(why.starts_with("mode_refused: "), "{line:?}: {why}");
    }

    // Git makes no link for this one, and no file either.
    let index = entry(
        "src/x.rs",
        "src/x.rs",
        "index 0000000..1234567 120000",
        "../tests/arith.rs",
    );
    assert_eq!(refused(&repo, "index", &index).0, "write_scope");
    // This is no mode line, and Git 2.54 dies from it. So it has said nothing about the patch.
    let tab = entry("src/x.rs", "src/x.rs", "new file mode\t120000", "../tests");
    let verdict = repo.verify_task(tab.as_bytes(), &link_task());
    assert_eq!(verdict.outcome, Outcome::NotRun);
    assert!(verdict.commands.is_empty());
}

/// `git apply --check` accepts this patch, and writing fails as it does on a full disk. Nobody can
/// tell the two apart, so the verdict does not blame the patch.
#[test]
fn a_patch_that_git_accepts_and_cannot_write_gets_no_verdict() {
    let repo = with("p-unwritten", |trusted| {
        std::fs::create_dir(trusted.join("docs")).expect("mkdir");
        std::fs::write(trusted.join("docs/a.md"), "text\n").expect("write");
    });
    let mut task = task();
    task.authorized_files.push("docs".to_owned());
    let verdict = repo.verify_task(new_file("docs").as_bytes(), &task);
    let why = blockers(&verdict);
    assert_eq!(verdict.outcome, Outcome::NotRun, "{why}");
    assert!(why.starts_with("git_apply: "), "{why}");
    assert_eq!(verdict.checks.last().expect("a check")["check"], "apply");
    assert!(verdict.commands.is_empty());
}

/// The text of these patches has no mode, so Git or the tree after applying has to show the link.
#[test]
fn a_link_that_the_base_has_is_no_way_to_another_file() {
    let repo = with("p-base-link", |trusted| {
        std::os::unix::fs::symlink("../..", trusted.join("src/up")).expect("symlink");
    });
    // The patch did not make the link, so a right patch is not wrong because of it.
    let right = repo.verify(&repo.candidate(|work| set_add(work, "a + b")));
    assert_eq!(right.outcome, Outcome::NotRun);
    assert_eq!(right.blockers, ["symlink_in_base: src/up"]);
    assert!(right.commands.is_empty());

    let (step, why) = refused(&repo, "through the link", &new_file("src/up/out.rs"));
    assert_eq!(step, "apply");
    assert!(why.contains("beyond a symbolic link"), "{why}");

    let other_target = "diff --git a/src/up b/src/up\n--- a/src/up\n+++ b/src/up\n@@ -1 +1 @@\n-../..\n\\ No newline at end of file\n+/etc\n\\ No newline at end of file\n";
    let copy = "diff --git a/src/up b/src/x.rs\nsimilarity index 100%\ncopy from src/up\ncopy to src/x.rs\n";
    for (patch, path) in [(other_target, "src/up"), (copy, "src/x.rs")] {
        let why = format!("mode_refused: symlink 120000 {path}");
        assert_eq!(
            refused(&repo, path, patch),
            ("write_scope_tree".into(), why)
        );
    }
}

/// A patch that makes one new file.
fn new_file(path: &str) -> String {
    format!(
        "diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1 @@\n+text\n"
    )
}
