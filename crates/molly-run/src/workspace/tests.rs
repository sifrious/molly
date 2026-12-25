//! The place where one process works on a run: its own checkout of the frozen base, the
//! diff of what the model wrote there, and the call of the verifier.

use std::os::unix::fs::PermissionsExt as _;

use super::*;
use crate::command::Command as Step;
use crate::testing::{self, Dir};

/// A run directory whose base is frozen, as the process with this epoch finds it.
pub(super) fn workspace(dir: &Dir, epoch: u64) -> Workspace {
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
        origin: dir.0.join("repo"),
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

/// A task that may write these files, with the protected entries of the fixture task.
pub(super) fn task(authorized: &[&str]) -> Task {
    serde_json::from_value(json!({
        "id": "t", "title": "t", "description": "d", "repo": "calc",
        "symbols": [], "acceptance": [],
        "authorized_files": authorized,
        "protected": ["tests/**", "Cargo.toml"],
        "verification": [{"cmd": ["cargo", "test", "--offline"], "timeout_s": 180}]
    }))
    .expect("task")
}

/// The edits of a reply, path and contents.
pub(super) fn edits(files: &[(&str, &str)]) -> Vec<FileEdit> {
    files
        .iter()
        .map(|(path, content)| FileEdit {
            path: (*path).to_owned(),
            content: (*content).to_owned(),
        })
        .collect()
}

/// Write one file of a task that authorizes only it, and give the diff.
fn apply_one(workspace: &Workspace, file: &str, code: &str) -> String {
    match workspace
        .apply(&task(&[file]), &edits(&[(file, code)]))
        .expect("apply")
    {
        Applied::Diff(diff) => diff,
        Applied::Refused(blockers) => panic!("{file} refused: {blockers:?}"),
    }
}

#[test]
fn the_diff_is_against_the_frozen_base() {
    let dir = Dir::new("diff");
    let workspace = workspace(&dir, 1);
    workspace.check_out().expect("checkout");
    let diff = apply_one(&workspace, "src/lib.rs", "pub fn one() {}\n");
    assert!(diff.contains("+pub fn one() {}"), "{diff}");

    // The second attempt starts from the base too, not from the first one.
    let diff = apply_one(&workspace, "src/lib.rs", "pub fn two() {}\n");
    assert!(diff.contains("+pub fn two() {}"), "{diff}");
    assert!(!diff.contains("pub fn one"), "{diff}");

    assert!(!diff.contains("new file"), "{diff}");

    let unchanged = std::fs::read_to_string(workspace.trusted.join("src/lib.rs")).expect("file");
    assert_eq!(apply_one(&workspace, "src/lib.rs", &unchanged), "");
}

/// Git says nothing about a file that its index does not have. The directory is missing too, and
/// a line in `.gitignore` is no reason to leave the file out: the verifier looks at it as well.
#[test]
fn a_file_that_is_not_there_yet_is_a_new_file_in_every_diff() {
    let dir = Dir::new("new-file");
    for (epoch, file) in [
        (1, "src/new.rs"),
        (2, "src/deep/down/new.rs"),
        (3, "src/made/new.rs"),
    ] {
        let workspace = workspace(&dir, epoch);
        workspace.check_out().expect("checkout");
        std::fs::write(workspace.candidate().join(".gitignore"), "made/\n").expect("write");
        for code in ["pub fn one() {}", "pub fn two() {}"] {
            let diff = apply_one(&workspace, file, &format!("{code}\n"));
            let body = format!("--- /dev/null\n+++ b/{file}\n@@ -0,0 +1 @@\n+{code}\n");
            assert!(diff.contains("new file mode 100644\n"), "{file}: {diff}");
            assert!(diff.ends_with(&body), "{file}: {diff}");
            assert_eq!(diff.matches("diff --git").count(), 1, "{file}: {diff}");
        }
    }
}

/// A path whose directory is a file, or that is a directory, is refused before anything is
/// written.
#[test]
fn a_path_that_is_no_file_on_the_disk_is_refused() {
    let dir = Dir::new("unwritable");
    let workspace = workspace(&dir, 1);
    workspace.check_out().expect("checkout");
    for (file, blocker) in [
        ("src/lib.rs/new.rs", "not_a_directory_on_the_way"),
        ("src", "not_a_regular_file"),
    ] {
        let applied = workspace
            .apply(&task(&[file]), &edits(&[(file, "x")]))
            .expect("apply");
        assert_eq!(
            applied,
            Applied::Refused(vec![format!("{blocker}: {file}")]),
            "{file}"
        );
    }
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
            "verify --repo {} --base {base} --candidate-base {base} --task {} --diff {} --out {} --state {} --origin {}",
            workspace.trusted.display(),
            dir.0.join("task.json").display(),
            out.join("candidate.diff").display(),
            out.display(),
            options.state_root.display(),
            workspace.origin.display()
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

/// A repository with these files. Every file holds its own path.
fn repository(dir: &Dir, name: &str, files: &[&str]) -> PathBuf {
    let root = dir.0.join(name);
    for file in files {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, file).expect("write");
    }
    root
}

/// The copy that `materialize` makes of a repository.
fn copied(dir: &Dir, repository: &Path) -> PathBuf {
    let name = repository.file_name().expect("name").to_string_lossy();
    let copy = dir.0.join(format!("{name}-copy"));
    materialize(repository, &copy).expect("base");
    copy
}

/// The files in the base that `materialize` makes of a repository, and the id of its tree.
fn frozen(dir: &Dir, repository: &Path) -> (Vec<String>, String) {
    let copy = copied(dir, repository);
    let files = git(&copy, &["ls-files"]).expect("files");
    let tree = git(&copy, &["rev-parse", "HEAD^{tree}"]).expect("tree");
    let ignored = git(&copy, &["status", "--porcelain", "--ignored"]).expect("status");
    assert_eq!(ignored, "", "the copy has a file that is not in the base");
    (files.lines().map(str::to_owned).collect(), tree)
}

const KEPT: [&str; 10] = [
    ".env.example",
    ".env.testing",
    ".envrc",
    ".github/ci.yml",
    ".gitkeep",
    "config/.env/notes",
    "config/env",
    "docs/molly.git/HEAD",
    "src/lib.rs",
    "src/target",
];

#[test]
fn the_copy_has_every_file_but_dotenv_files_and_build_output() {
    let dir = Dir::new("left-out");
    let (files, expected) = frozen(&dir, &repository(&dir, "plain", &KEPT));
    assert_eq!(files, KEPT);

    // Nothing in a directory that the copy leaves out refuses the repository.
    let more = [
        ".env",
        "src/.env",
        "a/b/.env",
        "target/x",
        "src/b/target/x",
        "target/package/.git",
    ];
    let all = [&KEPT[..], &more[..]].concat();
    let (files, tree) = frozen(&dir, &repository(&dir, "more", &all));
    assert_eq!(files, KEPT);
    assert_eq!(tree, expected);
}

/// The copy has the `target` directories in the `vendor/` at the root, and the check of a task
/// takes every `target` for left out. It does not matter, because no task can name a file there.
#[test]
fn a_task_names_only_files_that_the_copy_has() {
    let dir = Dir::new("named");
    let (mut task, _) = crate::load_task(&testing::fixture().join("task.json")).expect("task");
    for (number, (file, is_copied, is_accepted)) in [
        ("src/Calc.php", true, true),
        ("src/target", true, true),
        (".env/a.php", true, true),
        ("a/vendor/b.php", true, true),
        ("a/vendor/target/b.php", false, false),
        ("src/target/a.php", false, false),
        ("src/.env", false, false),
        ("vendor/a/b.php", true, false),
        ("vendor/a/target/b.php", true, false),
        ("vendor/a/.env", false, false),
    ]
    .into_iter()
    .enumerate()
    {
        let root = repository(&dir, &number.to_string(), &["lib.rs", file]);
        let files = frozen(&dir, &root).0;
        assert_eq!(files.contains(&file.to_owned()), is_copied, "{file}");
        task.authorized_files = vec![file.to_owned()];
        assert_eq!(crate::path_problem(&task).is_none(), is_accepted, "{file}");
    }
}

/// Git does not commit an ignored file, but a copy of it would stay in the run directory.
#[test]
fn a_dotenv_file_that_git_ignores_is_not_copied() {
    let dir = Dir::new("ignored");
    let root = repository(&dir, "ignoring", &[".env", "lib.rs"]);
    std::fs::write(root.join(".gitignore"), ".env\n").expect("write");
    let (files, _) = frozen(&dir, &root);
    assert_eq!(files, [".gitignore", "lib.rs"]);
}

/// The error about a repository that a run does not take. There is no copy of a part of it.
fn refused(dir: &Dir, repository: &Path) -> String {
    let copy = dir.0.join("refused");
    let error = materialize(repository, &copy).expect_err("refused");
    assert!(!copy.exists(), "{error}");
    error.to_string()
}

#[test]
fn a_link_stops_the_copy_unless_its_name_is_left_out() {
    let dir = Dir::new("links");
    let root = repository(&dir, "linked", &["lib.rs"]);
    let link = |name: &str| std::os::unix::fs::symlink("lib.rs", root.join(name)).expect("link");
    link(".env");
    assert_eq!(frozen(&dir, &root).0, ["lib.rs"]);
    let mut seen = list(&root, Path::new("")).expect("files");
    seen.sort();
    assert_eq!(
        seen,
        [".env", "lib.rs"].map(PathBuf::from),
        "the run says that it left the link out"
    );

    link("target");
    assert_eq!(
        refused(&dir, &root),
        format!(
            "fixture contains a symlink: {}",
            root.join("target").display()
        )
    );
}

/// Composer links a package that comes from a directory of this machine. A package has the
/// files that its maker put in, so a directory `target` in it is no build output.
#[test]
fn the_vendor_at_the_root_comes_without_its_links() {
    let dir = Dir::new("vendor");
    let kept = [
        "a/vendor/lib.rs",
        "vendor/a/b/target/x.php",
        "vendor/autoload.php",
        "vendor/target/y.php",
    ];
    let more = ["vendor/.env", "vendor/a/.env", "a/vendor/target/z"];
    let root = repository(&dir, "php", &[&kept[..], &more[..]].concat());
    for (target, name) in [
        ("../a", "vendor/a/linked"),
        ("autoload.php", "vendor/link.php"),
        ("nowhere", "vendor/target/broken"),
    ] {
        std::os::unix::fs::symlink(target, root.join(name)).expect("link");
    }
    assert_eq!(frozen(&dir, &root).0, kept);

    for place in ["a/vendor", "vendors"] {
        let elsewhere = repository(&dir, "elsewhere", &["lib.rs"]).join(place);
        std::fs::create_dir_all(&elsewhere).expect("mkdir");
        let link = elsewhere.join("link.rs");
        std::os::unix::fs::symlink("lib.rs", &link).expect("link");
        assert_eq!(
            refused(&dir, &dir.0.join("elsewhere")),
            format!("fixture contains a symlink: {}", link.display())
        );
        std::fs::remove_file(link).expect("remove the link");
    }
}

#[test]
fn a_vendor_that_is_a_link_refuses_the_repository() {
    let dir = Dir::new("vendor-link");
    let root = repository(&dir, "php", &["packages/autoload.php"]);
    std::os::unix::fs::symlink("packages", root.join("vendor")).expect("link");
    assert_eq!(
        refused(&dir, &root),
        format!(
            "fixture contains a symlink: {}",
            root.join("vendor").display()
        )
    );
}

/// Most PHP projects keep `vendor/` out of Git. The verifier takes it from the copy.
#[test]
fn a_vendor_that_git_ignores_is_in_the_copy_and_not_in_the_base() {
    let dir = Dir::new("vendor-ignored");
    let root = repository(&dir, "php", &["a.php", "vendor/a/b.php"]);
    std::fs::write(root.join(".gitignore"), "/vendor/\n").expect("write");
    let copy = dir.0.join("copy");
    materialize(&root, &copy).expect("base");
    let files = git(&copy, &["ls-files"]).expect("files");
    assert_eq!(files, ".gitignore\na.php\n");
    assert!(copy.join("vendor/a/b.php").is_file());
}

/// The disk of a Mac does not look at the case of letters, so Git finds `.GIT` there.
#[test]
fn a_git_entry_of_any_kind_refuses_the_repository() {
    let dir = Dir::new("git-entry");
    let files = ["a/lib.rs", "lib.rs", "z/lib.rs"];
    for (label, entry) in [
        ("file", ".git"),
        ("nested-file", "a/b/.git"),
        ("directory", ".git/HEAD"),
        ("nested-directory", "z/.git/HEAD"),
        ("capitals", "a/.GIT"),
        ("mixed", ".Git/HEAD"),
        ("package-from-source", "vendor/a/b/.git/HEAD"),
        ("file-in-a-package", "vendor/a/b/.git"),
        ("link", "a/.git"),
        ("link-in-a-package", "vendor/a/.git"),
        ("link-in-capitals", ".GIT"),
    ] {
        let root = repository(&dir, label, &files);
        if label.starts_with("link") {
            let link = root.join(entry);
            std::fs::create_dir_all(link.parent().expect("parent")).expect("mkdir");
            std::os::unix::fs::symlink("lib.rs", link).expect("link");
        } else {
            repository(&dir, label, &[entry]);
        }
        let named = root.join(entry.trim_end_matches("/HEAD"));
        assert_eq!(
            refused(&dir, &root),
            format!(
                "repo has a .git entry: {}. A run commits in its copy of the repository, so the copy must not lead to a real one. Give the task a copy without it, for example made with rsync -a --exclude .git. If repo is a repository of yours, you can also name a commit of it in revision. The run then works on that commit, without what is not committed yet.",
                named.display()
            )
        );
    }
}

/// What `test_left_out` says about a repository with these files and the copy of it.
fn left_out_test(dir: &Dir, name: &str, files: &[&str], entries: &[&str]) -> Option<String> {
    let root = repository(dir, name, files);
    for file in files.iter().filter(|file| file.ends_with(".gitignore")) {
        std::fs::write(root.join(file), "target/\n").expect("write");
    }
    let entries: Vec<String> = entries.iter().map(|entry| (*entry).to_owned()).collect();
    test_left_out(&root, &copied(dir, &root), &entries).expect("the directories can be read")
}

#[test]
fn a_test_below_a_target_directory_that_an_entry_selects_is_found() {
    let dir = Dir::new("left-out-tests");
    let files = [
        "lib.rs",
        "tests/a.rs",
        "tests/target/deep/z.php",
        "tests/target/y.rs",
        "tests/x/target/b.rs",
    ];
    for (name, entries, expected) in [
        (
            "all",
            &["lib.rs", "tests/**"][..],
            Some("tests/target/deep/z.php"),
        ),
        ("below", &["tests/x/**"], Some("tests/x/target/b.rs")),
        (
            "inside",
            &["tests/target/deep/**"],
            Some("tests/target/deep/z.php"),
        ),
        (
            "second",
            &["tests/no/**", "tests/x/**"],
            Some("tests/x/target/b.rs"),
        ),
        // A path is in the base or it is not. Nobody has to look for it.
        ("exact", &["tests/a.rs", "tests/target/y.rs"], None),
        ("missing", &["tests/no/**"], None),
        ("nothing", &[], None),
    ] {
        let found = left_out_test(&dir, name, &files, entries);
        assert_eq!(found.as_deref(), expected, "{name}");
    }
}

/// Only a file that can have a test is worth a refusal.
#[test]
fn another_file_below_a_target_directory_is_no_test() {
    let dir = Dir::new("left-out-others");
    let files = [
        "tests/.env",
        "tests/a.rs",
        "tests/target/a.json",
        "tests/target/b.rs.txt",
    ];
    assert_eq!(left_out_test(&dir, "others", &files, &["tests/**"]), None);
}

/// Build output of a repository that says so. The copy has the `.gitignore` too.
#[test]
fn a_test_that_git_ignores_is_no_part_of_the_repository() {
    let dir = Dir::new("left-out-ignored");
    let files = [
        "tests/a.rs",
        "tests/target/debug/build/out.rs",
        "tests/target/z.rs",
    ];
    for (name, ignore) in [("top", ".gitignore"), ("nested", "tests/.gitignore")] {
        let files = [&files[..], &[ignore]].concat();
        assert_eq!(
            left_out_test(&dir, name, &files, &["tests/**"]),
            None,
            "{name}"
        );
        let inside = ["tests/target/debug/**"];
        let name = format!("{name}-inside");
        assert_eq!(left_out_test(&dir, &name, &files, &inside), None, "{name}");
    }
    // This one is about another directory.
    let files = [&files[..], &["src/.gitignore"]].concat();
    assert_eq!(
        left_out_test(&dir, "other", &files, &["tests/**"]).as_deref(),
        Some("tests/target/debug/build/out.rs")
    );
}

/// The copy has the files that Git ignores for another reason, and Git never commits them. They
/// are no part of the repository either, and the copy did not leave them out.
#[test]
fn a_test_that_the_copy_has_is_not_left_out() {
    let dir = Dir::new("left-out-kept");
    let root = repository(
        &dir,
        "kept",
        &["tests/a.rs", "tests/later.rs", ".gitignore"],
    );
    std::fs::write(root.join(".gitignore"), "later.rs\n").expect("write");
    let found = test_left_out(&root, &copied(&dir, &root), &["tests/**".to_owned()]);
    assert_eq!(found.expect("read"), None);
}

/// Nobody could say then that all tests are there.
#[test]
fn a_directory_that_cannot_be_read_is_an_error() {
    let dir = Dir::new("left-out-locked");
    let root = repository(&dir, "locked", &["lib.rs", "tests/target/a.rs"]);
    let copy = copied(&dir, &root);
    let locked = root.join("tests/target");
    let mode = |mode| std::fs::Permissions::from_mode(mode);
    std::fs::set_permissions(&locked, mode(0o000)).expect("lock");
    let entries = ["tests/**".to_owned()];
    let found = test_left_out(&root, &copy, &entries);
    std::fs::write(copy.join(".gitignore"), "target/\n").expect("write");
    let ignored = test_left_out(&root, &copy, &entries);
    std::fs::set_permissions(&locked, mode(0o755)).expect("unlock");
    let error = found.expect_err("no list").to_string();
    assert!(error.starts_with("read fixture: "), "{error}");
    let ignored = ignored.expect("nobody opens a directory that Git ignores");
    assert_eq!(ignored, None);
}

/// `.gitignore` can name one file. The next one is still found.
#[test]
fn a_test_that_git_ignores_by_its_name_is_passed_over() {
    let dir = Dir::new("left-out-name");
    let files = ["lib.rs", "tests/target/a.rs", "tests/target/z.rs"];
    let root = repository(&dir, "name", &files);
    std::fs::write(root.join(".gitignore"), "a.rs\n").expect("write");
    let found = test_left_out(&root, &copied(&dir, &root), &["tests/**".to_owned()]);
    let found = found.expect("the directories can be read");
    assert_eq!(found.as_deref(), Some("tests/target/z.rs"));
}
