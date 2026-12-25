//! What a candidate may write, tried with replies that try to write what they may not. Each
//! refusal leaves the checkout exactly as it was.

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use molly_verify::git;

use super::super::tests::{edits, task, workspace};
use super::super::{Applied, Workspace};
use crate::testing::Dir;

/// Every file of the checkout below `root`, with its bytes, and what Git says about it. Two
/// equal snapshots mean that nothing was written.
fn snapshot(root: &Path) -> (Vec<(String, Vec<u8>)>, String) {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .expect("read")
            .map(|e| e.expect("entry"))
            .collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            let name = path
                .strip_prefix(root)
                .expect("inside")
                .display()
                .to_string();
            if name == ".git" {
                continue;
            }
            let kind = entry.file_type().expect("type");
            if kind.is_symlink() {
                let to = std::fs::read_link(&path).expect("link");
                out.push((name, to.display().to_string().into_bytes()));
            } else if kind.is_dir() {
                out.push((format!("{name}/"), Vec::new()));
                walk(root, &path, out);
            } else {
                out.push((name, std::fs::read(&path).expect("file")));
            }
        }
    }
    let mut files = Vec::new();
    walk(root, root, &mut files);
    let status = git(root, &["status", "--porcelain=v1", "-z", "--ignored"]).expect("status");
    (files, status)
}

/// A checkout in which an earlier attempt already wrote something, so that "unchanged" means more
/// than "still the base".
fn dirty_checkout(dir: &Dir) -> Workspace {
    let workspace = workspace(dir, 1);
    workspace.check_out().expect("checkout");
    let applied = workspace
        .apply(
            &task(&["src/lib.rs", "src/new.rs"]),
            &edits(&[("src/lib.rs", "pub fn one() {}\n"), ("src/new.rs", "x\n")]),
        )
        .expect("apply");
    assert!(matches!(applied, Applied::Diff(_)), "{applied:?}");
    workspace
}

/// Apply `files` for a task that authorizes `authorized`, expect a refusal with `blockers`, and
/// check that the checkout did not change.
fn refused(workspace: &Workspace, authorized: &[&str], files: &[(&str, &str)], blockers: &[&str]) {
    let before = snapshot(&workspace.candidate());
    let applied = workspace
        .apply(&task(authorized), &edits(files))
        .expect("apply");
    let expected: Vec<String> = blockers.iter().map(|b| (*b).to_owned()).collect();
    assert_eq!(applied, Applied::Refused(expected), "{files:?}");
    assert_eq!(
        snapshot(&workspace.candidate()),
        before,
        "{files:?} changed the checkout"
    );
}

#[test]
fn every_authorized_file_is_written_in_one_attempt() {
    let dir = Dir::new("scope-all");
    let workspace = workspace(&dir, 1);
    workspace.check_out().expect("checkout");
    let authorized = ["src/lib.rs", "src/two.rs", "src/deep/three.rs"];
    let files = [
        ("src/lib.rs", "pub fn one() {}\n"),
        ("src/two.rs", "pub fn two() {}\n"),
        ("src/deep/three.rs", "pub fn three() {}\n"),
    ];
    let Applied::Diff(diff) = workspace
        .apply(&task(&authorized), &edits(&files))
        .expect("apply")
    else {
        panic!("refused");
    };
    assert_eq!(diff.matches("diff --git").count(), 3, "{diff}");
    for (path, content) in files {
        assert!(diff.contains(&format!("+++ b/{path}\n")), "{diff}");
        let written = std::fs::read_to_string(workspace.candidate().join(path)).expect("file");
        assert_eq!(written, content);
    }
}

/// A file that the reply leaves out is the one of the base, also when an earlier attempt changed
/// it or made it.
#[test]
fn a_file_the_reply_leaves_out_goes_back_to_the_base() {
    let dir = Dir::new("scope-reset");
    let workspace = dirty_checkout(&dir);
    let authorized = ["src/lib.rs", "src/new.rs"];
    let Applied::Diff(diff) = workspace
        .apply(&task(&authorized), &edits(&[("src/new.rs", "y\n")]))
        .expect("apply")
    else {
        panic!("refused");
    };
    assert_eq!(diff.matches("diff --git").count(), 1, "{diff}");
    assert!(diff.contains("+++ b/src/new.rs\n"), "{diff}");
    assert!(!diff.contains("pub fn one"), "{diff}");
    let base = std::fs::read(workspace.trusted.join("src/lib.rs")).expect("base");
    let now = std::fs::read(workspace.candidate().join("src/lib.rs")).expect("file");
    assert_eq!(now, base);

    // And a new file that the reply leaves out is gone, from the disk and from the diff.
    let Applied::Diff(diff) = workspace
        .apply(
            &task(&authorized),
            &edits(&[("src/lib.rs", "pub fn z() {}\n")]),
        )
        .expect("apply")
    else {
        panic!("refused");
    };
    assert!(!workspace.candidate().join("src/new.rs").exists());
    assert!(!diff.contains("src/new.rs"), "{diff}");
    assert_eq!(diff.matches("diff --git").count(), 1, "{diff}");
}

#[test]
fn a_path_outside_the_authorized_files_refuses_every_file() {
    let dir = Dir::new("scope-unauthorized");
    let workspace = dirty_checkout(&dir);
    refused(
        &workspace,
        &["src/lib.rs", "src/new.rs"],
        &[("src/lib.rs", "pub fn two() {}\n"), ("src/other.rs", "x\n")],
        &["unauthorized_path: src/other.rs"],
    );
    // Another case of the same letters is another path to the task, and one file on a Mac.
    refused(
        &workspace,
        &["src/lib.rs", "src/new.rs"],
        &[("SRC/lib.rs", "pub fn two() {}\n")],
        &["unauthorized_path: SRC/lib.rs"],
    );
}

#[test]
fn a_path_that_leaves_the_checkout_is_refused() {
    let dir = Dir::new("scope-escape");
    let workspace = dirty_checkout(&dir);
    let outside = dir.0.join("outside.rs");
    for path in [
        "../outside.rs",
        "../../outside.rs",
        "src/../../outside.rs",
        "src/../src/lib.rs",
        "./src/lib.rs",
        "/etc/hosts",
        "src//lib.rs",
        "src/./lib.rs",
        "src/lib.rs/",
        "",
    ] {
        refused(
            &workspace,
            &["src/lib.rs", path],
            &[("src/lib.rs", "pub fn two() {}\n"), (path, "pwned\n")],
            &[&format!("path_escape: {path}")],
        );
    }
    assert!(!outside.exists());
}

/// A link that the checkout gains, on the way to an authorized file or in its place, is never
/// written through. The run never makes one; this is the check if something else does.
#[test]
fn a_path_through_a_link_is_refused() {
    let dir = Dir::new("scope-link");
    let workspace = dirty_checkout(&dir);
    let outside = dir.0.join("outside");
    std::fs::create_dir_all(&outside).expect("mkdir");
    std::fs::write(outside.join("target.rs"), "keep\n").expect("write");
    let candidate = workspace.candidate();
    std::os::unix::fs::symlink(&outside, candidate.join("src/linked")).expect("link dir");
    std::os::unix::fs::symlink(outside.join("target.rs"), candidate.join("src/file.rs"))
        .expect("link file");

    refused(
        &workspace,
        &["src/lib.rs", "src/linked/a.rs"],
        &[
            ("src/lib.rs", "pub fn two() {}\n"),
            ("src/linked/a.rs", "pwned\n"),
        ],
        &["symlink_in_path: src/linked/a.rs"],
    );
    refused(
        &workspace,
        &["src/lib.rs", "src/file.rs"],
        &[
            ("src/lib.rs", "pub fn two() {}\n"),
            ("src/file.rs", "pwned\n"),
        ],
        &["symlink_in_path: src/file.rs"],
    );
    // A link in the place of an authorized file refuses also a reply that leaves that file out,
    // because the file would go back to the base through the link.
    refused(
        &workspace,
        &["src/lib.rs", "src/file.rs"],
        &[("src/lib.rs", "pub fn two() {}\n")],
        &["symlink_in_path: src/file.rs"],
    );
    assert!(!outside.join("a.rs").exists());
    assert_eq!(
        std::fs::read_to_string(outside.join("target.rs")).expect("file"),
        "keep\n"
    );
}

#[test]
fn an_edit_to_a_protected_test_is_refused() {
    let dir = Dir::new("scope-protected");
    let workspace = dirty_checkout(&dir);
    // The task itself names the test: protected still wins.
    for path in [
        "tests/arith.rs",
        "Tests/arith.rs",
        "tests/new.rs",
        "Cargo.toml",
    ] {
        refused(
            &workspace,
            &["src/lib.rs", path],
            &[
                ("src/lib.rs", "pub fn two() {}\n"),
                (path, "#[test] fn ok() {}\n"),
            ],
            &[&format!("protected_path: {path}")],
        );
    }
    // And a reply that names it while the task does not.
    refused(
        &workspace,
        &["src/lib.rs", "src/new.rs"],
        &[("tests/arith.rs", "")],
        &["protected_path: tests/arith.rs"],
    );
}

#[test]
fn a_file_named_twice_is_refused() {
    let dir = Dir::new("scope-twice");
    let workspace = dirty_checkout(&dir);
    let authorized = ["src/lib.rs", "src/new.rs"];
    refused(
        &workspace,
        &authorized,
        &[
            ("src/lib.rs", "pub fn two() {}\n"),
            ("src/new.rs", "a\n"),
            ("src/lib.rs", "pub fn three() {}\n"),
        ],
        &["duplicate_path: src/lib.rs"],
    );
    refused(
        &workspace,
        &["src/lib.rs", "src/Lib.rs"],
        &[("src/lib.rs", "a\n"), ("src/Lib.rs", "b\n")],
        &["duplicate_path: src/Lib.rs"],
    );
}

#[test]
fn a_reply_with_no_file_is_refused() {
    let dir = Dir::new("scope-empty");
    let workspace = dirty_checkout(&dir);
    refused(
        &workspace,
        &["src/lib.rs", "src/new.rs"],
        &[],
        &["reply_names_no_file"],
    );
}

#[test]
fn files_that_decide_the_build_or_lead_to_git_are_refused() {
    let dir = Dir::new("scope-build");
    let workspace = dirty_checkout(&dir);
    for (path, blocker) in [
        ("build.rs", "build_control_path"),
        ("src/.git/config", "repository_path"),
        ("src/.GIT/HEAD", "repository_path"),
        ("src/.env", "left_out_path"),
        ("target/debug/x", "left_out_path"),
    ] {
        refused(
            &workspace,
            &["src/lib.rs", path],
            &[(path, "x\n")],
            &[&format!("{blocker}: {path}")],
        );
    }
}

/// Every reason is named, not only the first.
#[test]
fn each_refused_file_has_its_own_blocker() {
    let dir = Dir::new("scope-each");
    let workspace = dirty_checkout(&dir);
    refused(
        &workspace,
        &["src/lib.rs", "src/new.rs"],
        &[
            ("src/lib.rs", "a\n"),
            ("src/other.rs", "b\n"),
            ("tests/arith.rs", "c\n"),
            ("../x", "d\n"),
        ],
        &[
            "unauthorized_path: src/other.rs",
            "protected_path: tests/arith.rs",
            "path_escape: ../x",
        ],
    );
}

/// When the disk fails after the first file, the first file is put back.
#[test]
fn a_write_that_fails_halfway_puts_back_what_it_wrote() {
    let dir = Dir::new("scope-halfway");
    let workspace = dirty_checkout(&dir);
    let candidate = workspace.candidate();
    let locked = candidate.join("locked");
    std::fs::create_dir(&locked).expect("mkdir");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).expect("mode");
    let before = snapshot(&candidate);

    let error = workspace
        .apply(
            &task(&["src/lib.rs", "locked/new.rs"]),
            &edits(&[
                ("src/lib.rs", "pub fn two() {}\n"),
                ("locked/new.rs", "x\n"),
            ]),
        )
        .expect_err("a directory that cannot be written");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).expect("mode");
    assert!(
        error.to_string().starts_with("write candidate: "),
        "{error}"
    );
    assert_eq!(
        snapshot(&candidate),
        before,
        "the files and the index are as they were"
    );
}

/// A file keeps its mode, as a write in place would keep it.
#[test]
fn a_file_keeps_its_mode() {
    let dir = Dir::new("scope-mode");
    let workspace = workspace(&dir, 1);
    workspace.check_out().expect("checkout");
    let file = workspace.candidate().join("src/lib.rs");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o750)).expect("mode");
    workspace
        .apply(&task(&["src/lib.rs"]), &edits(&[("src/lib.rs", "x\n")]))
        .expect("apply");
    let mode = std::fs::metadata(&file).expect("meta").permissions().mode();
    assert_eq!(mode & 0o777, 0o750);
}

/// The tasks that Merry hands Molly in the wave 0 contract (`handoff.v1`, every fixture): a reply
/// may write all of their authorized files in one candidate, and never their protected test.
#[test]
fn the_tasks_of_the_handoff_contract_write_every_authorized_file_at_once() {
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/wave0/fixtures/handoff");
    let mut names: Vec<_> = std::fs::read_dir(&fixtures)
        .expect("handoff fixtures")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    names.sort();
    assert!(names.len() >= 3, "{names:?}");
    for (index, name) in names.iter().enumerate() {
        let handoff: serde_json::Value =
            serde_json::from_slice(&std::fs::read(name).expect("read")).expect("json");
        let task: crate::Task =
            serde_json::from_value(handoff["task"].clone()).expect("a task as molly-run reads it");
        assert!(crate::reply::wants_files(&task), "{}", name.display());
        let test = task
            .required_tests
            .as_ref()
            .and_then(|tests| tests.first())
            .cloned()
            .unwrap_or_else(|| task.protected[0].clone());

        // A base with the test and every authorized file but the last, which is new.
        let dir = Dir::new(&format!("scope-handoff-{index}"));
        let repo = dir.0.join("repo");
        let (last, kept) = task.authorized_files.split_last().expect("files");
        for path in kept.iter().chain([&test]) {
            let file = repo.join(path);
            std::fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
            std::fs::write(file, format!("base of {path}\n")).expect("write");
        }
        let trusted = dir.0.join("work/trusted-e1");
        let base = super::super::materialize(&repo, &trusted).expect("base");
        let workspace = Workspace {
            dir: dir.0.clone(),
            trusted,
            origin: dir.0.join("repo"),
            base,
            epoch: 1,
        };
        workspace.check_out().expect("checkout");

        let all: Vec<(&str, String)> = task
            .authorized_files
            .iter()
            .map(|path| (path.as_str(), format!("new {path}\n")))
            .collect();
        let named: Vec<(&str, &str)> = all.iter().map(|(p, c)| (*p, c.as_str())).collect();
        let code = serde_json::json!({
            "summary": "all",
            "files": named.iter().map(|(p, c)| serde_json::json!({"path": p, "content": c})).collect::<Vec<_>>()
        })
        .to_string();
        let read = crate::reply::edits(&task, &code).expect("envelope");
        let Applied::Diff(diff) = workspace.apply(&task, &read).expect("apply") else {
            panic!("{} refused", name.display());
        };
        assert_eq!(
            diff.matches("diff --git").count(),
            task.authorized_files.len(),
            "{diff}"
        );
        assert!(diff.contains(&format!("+++ b/{last}\n")), "{diff}");

        let mut with_test = named.clone();
        with_test.push((test.as_str(), "it()->skip();\n"));
        let before = snapshot(&workspace.candidate());
        assert_eq!(
            workspace.apply(&task, &edits(&with_test)).expect("apply"),
            Applied::Refused(vec![format!("protected_path: {test}")]),
            "{}",
            name.display()
        );
        assert_eq!(snapshot(&workspace.candidate()), before);
    }
}

/// Cases where PHP accepts a proposal and the run refuses it, on purpose. Never the other way.
const REFUSES_MORE_THAN_PHP: [&str; 4] = [
    // PHP's validator lets a top-level key that it does not know through; the envelope does not.
    "18-top-level-extra-key",
    // PHP's json_decode keeps the last value of a key given twice; the envelope refuses the key.
    // In 24 the first path is the protected test, which PHP never sees.
    "23-files-key-twice",
    "24-path-key-twice",
    // Two spellings of one path on a Mac: PHP takes them as two files.
    "25-same-path-in-another-case",
];

/// What PHP's `GenerateChanges::validateProposal` decides about each case of
/// `resources/parity/proposal-scope`, the run decides too: `accepted`, or a refusal of the same
/// kind. `php scripts/parity/proposal-scope.php --write` regenerates the corpus.
#[test]
fn proposals_are_accepted_and_refused_as_php_does() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let corpus = root.join("resources/parity/proposal-scope");
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(corpus.join("expected.json")).expect("corpus"))
            .expect("json");
    assert_eq!(
        manifest["source_sha256"].as_str(),
        Some(
            molly_verify::sha256_hex(
                &std::fs::read(root.join("src/Actions/GenerateChanges.php")).expect("source")
            )
            .as_str()
        ),
        "GenerateChanges.php changed. Run: php scripts/parity/proposal-scope.php --write"
    );
    let cases = manifest["cases"].as_array().expect("cases");
    assert!(cases.len() >= 25, "the corpus lost cases");
    let mut mismatches = Vec::new();
    for case in cases {
        let name = case["name"].as_str().expect("name");
        let input: serde_json::Value = serde_json::from_slice(
            &std::fs::read(corpus.join(case["file"].as_str().expect("file"))).expect("case"),
        )
        .expect("case json");
        let test = input["required_test"].as_str().expect("test").to_owned();
        let task: crate::Task = serde_json::from_value(serde_json::json!({
            "id": "t", "title": "t", "description": "d", "repo": "r",
            "symbols": [], "acceptance": [],
            "authorized_files": input["authorized_files"],
            "protected": [test],
            "required_tests": [test],
            "verification": [{"cmd": ["php", "artisan", "test"], "timeout_s": 60}]
        }))
        .expect("task");
        let code = match input["proposal_text"].as_str() {
            Some(text) => text.to_owned(),
            None => input["proposal"].to_string(),
        };
        let blockers = match crate::reply::edits(&task, &code) {
            Ok(read) => super::refusals(&task, &read),
            Err(blockers) => blockers,
        };
        let rust = if blockers.is_empty() {
            "accepted"
        } else if blockers.iter().any(|b| b.starts_with("protected_path: ")) {
            "PROTECTED_TEST_CHANGED"
        } else {
            "GENERATION_INVALID"
        };
        let php = case["expected"].as_str().expect("expected");
        let more = REFUSES_MORE_THAN_PHP.contains(&name);
        let agrees = if more {
            php == "accepted" && rust != "accepted"
        } else {
            php == rust
        };
        if !agrees {
            mismatches.push(format!("{name}: php {php}, rust {rust} {blockers:?}"));
        }
    }
    assert!(mismatches.is_empty(), "{mismatches:#?}");
}

/// A task with these authorized and protected entries.
fn task_with(authorized: &[&str], protected: &[&str]) -> crate::Task {
    let mut task = task(authorized);
    task.protected = protected.iter().map(|p| (*p).to_owned()).collect();
    task
}

/// A checkout of a base with these files, each holding its own path.
fn checkout_of(dir: &Dir, files: &[&str]) -> Workspace {
    let repo = dir.0.join("repo");
    for path in files {
        let file = repo.join(path);
        std::fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
        std::fs::write(file, path).expect("write");
    }
    let trusted = dir.0.join("work/trusted-e1");
    let base = super::super::materialize(&repo, &trusted).expect("base");
    let workspace = Workspace {
        dir: dir.0.clone(),
        trusted,
        origin: dir.0.join("repo"),
        base,
        epoch: 1,
    };
    workspace.check_out().expect("checkout");
    workspace
}

/// Whether the disk of `root` finds `alias` when another spelling of it is there.
fn folds(root: &Path, alias: &str) -> bool {
    std::fs::symlink_metadata(root.join(alias)).is_ok()
}

/// Another case of a letter outside ASCII, and another Unicode normalisation, name the protected
/// file on a Mac. The text check folds the case; the disk check catches the rest.
#[test]
fn another_spelling_of_a_protected_file_is_refused() {
    let dir = Dir::new("scope-unicode");
    let protected = "data/\u{c4}rger.rs"; // Ä, composed
    let workspace = checkout_of(&dir, &["src/lib.rs", protected]);
    let candidate = workspace.candidate();
    // Lowercase ä, composed: the text says it is the protected file.
    let lower = "data/\u{e4}rger.rs";
    let before = snapshot(&candidate);
    assert_eq!(
        workspace
            .apply(
                &task_with(&["src/lib.rs", lower], &[protected]),
                &edits(&[("src/lib.rs", "a\n"), (lower, "pwned\n")]),
            )
            .expect("apply"),
        Applied::Refused(vec![format!("protected_path: {lower}")])
    );
    assert_eq!(snapshot(&candidate), before);
    // A, then the combining diaeresis: only the disk can say that it is the same file.
    let decomposed = "data/A\u{308}rger.rs";
    let task = task_with(&["src/lib.rs", decomposed], &[protected]);
    let before = snapshot(&candidate);
    let applied = workspace
        .apply(
            &task,
            &edits(&[("src/lib.rs", "a\n"), (decomposed, "pwned\n")]),
        )
        .expect("apply");
    if folds(&candidate, decomposed) {
        assert_eq!(
            applied,
            Applied::Refused(vec![format!("case_alias: {decomposed}")])
        );
        assert_eq!(snapshot(&candidate), before);
    } else {
        assert!(matches!(applied, Applied::Diff(_)), "{applied:?}");
    }
    assert_eq!(
        std::fs::read_to_string(candidate.join(protected)).expect("protected"),
        protected
    );
}

/// The base has `src/lib.rs` and the task names `src/Lib.rs`. On a Mac that is the same file, so
/// neither a write nor a reset to the base (which has no `src/Lib.rs`, so would remove it) may
/// touch it.
#[test]
fn a_name_that_the_disk_finds_under_another_case_is_refused() {
    let dir = Dir::new("scope-alias");
    let workspace = checkout_of(&dir, &["src/lib.rs", "src/two.rs"]);
    let candidate = workspace.candidate();
    if !folds(&candidate, "src/Lib.rs") {
        return;
    }
    let authorized = ["src/two.rs", "src/Lib.rs"];
    refused(
        &workspace,
        &authorized,
        &[("src/two.rs", "b\n")],
        &["case_alias: src/Lib.rs"],
    );
    refused(
        &workspace,
        &authorized,
        &[("src/Lib.rs", "pwned\n")],
        &["case_alias: src/Lib.rs"],
    );
    assert_eq!(
        std::fs::read_to_string(candidate.join("src/lib.rs")).expect("file"),
        "src/lib.rs"
    );
}

/// A hard link is never written: one to a protected test is that test, and one to a file outside
/// the checkout would carry the write out of it.
#[test]
fn a_hard_link_is_refused() {
    let dir = Dir::new("scope-hardlink");
    let workspace = dirty_checkout(&dir);
    let candidate = workspace.candidate();
    std::fs::hard_link(
        candidate.join("tests/arith.rs"),
        candidate.join("src/alias.rs"),
    )
    .expect("link to the test");
    let outside = dir.0.join("outside.rs");
    std::fs::write(&outside, "keep\n").expect("write");
    std::fs::hard_link(&outside, candidate.join("src/out.rs")).expect("link outside");
    refused(
        &workspace,
        &["src/lib.rs", "src/alias.rs"],
        &[("src/alias.rs", "pwned\n")],
        &["protected_path: src/alias.rs"],
    );
    refused(
        &workspace,
        &["src/lib.rs", "src/out.rs"],
        &[("src/lib.rs", "a\n"), ("src/out.rs", "pwned\n")],
        &["hard_link: src/out.rs"],
    );
    assert_eq!(
        std::fs::read_to_string(&outside).expect("outside"),
        "keep\n"
    );
}

/// When Git cannot take the index, nothing that was written stays.
#[test]
fn a_held_index_lock_puts_back_what_was_written() {
    let dir = Dir::new("scope-lock");
    let workspace = dirty_checkout(&dir);
    let candidate = workspace.candidate();
    let index = workspace.index_file(&candidate).expect("index");
    let lock = index.with_file_name("index.lock");
    let before = snapshot(&candidate);
    std::fs::write(&lock, "").expect("lock");
    let error = workspace
        .apply(
            &task(&["src/lib.rs", "src/new.rs", "src/third.rs"]),
            &edits(&[("src/lib.rs", "pub fn x() {}\n"), ("src/third.rs", "t\n")]),
        )
        .expect_err("the index is held");
    std::fs::remove_file(&lock).expect("unlock");
    assert!(error.to_string().starts_with("git "), "{error}");
    assert_eq!(snapshot(&candidate), before);
}

/// A name of 254 bytes is written: the temporary file next to it has a short name of its own.
#[test]
fn a_name_near_the_limit_is_written() {
    let dir = Dir::new("scope-long");
    let workspace = workspace(&dir, 1);
    workspace.check_out().expect("checkout");
    let path = format!("src/{}.rs", "a".repeat(251));
    let Applied::Diff(diff) = workspace
        .apply(&task(&[&path]), &edits(&[(&path, "x\n")]))
        .expect("apply")
    else {
        panic!("refused");
    };
    assert!(diff.contains(&path), "{diff}");
}

/// A backtick or a line break is part of a name like any other byte.
#[test]
fn a_name_with_a_backtick_or_a_line_break_is_written() {
    let dir = Dir::new("scope-odd-name");
    let workspace = workspace(&dir, 1);
    workspace.check_out().expect("checkout");
    let files = [("src/a`b.rs", "a\n"), ("src/a\nb.rs", "b\n")];
    let applied = workspace
        .apply(&task(&["src/a`b.rs", "src/a\nb.rs"]), &edits(&files))
        .expect("apply");
    assert!(matches!(applied, Applied::Diff(_)), "{applied:?}");
    for (path, content) in files {
        assert_eq!(
            std::fs::read_to_string(workspace.candidate().join(path)).expect("file"),
            content
        );
    }
}

/// A directory that only a file of an earlier attempt had goes when the file goes back to the
/// base.
#[test]
fn a_reset_leaves_no_empty_directory() {
    let dir = Dir::new("scope-empty-dir");
    let workspace = workspace(&dir, 1);
    workspace.check_out().expect("checkout");
    let authorized = ["src/lib.rs", "src/deep/down/new.rs"];
    workspace
        .apply(
            &task(&authorized),
            &edits(&[("src/deep/down/new.rs", "x\n")]),
        )
        .expect("apply");
    assert!(workspace.candidate().join("src/deep/down/new.rs").is_file());
    workspace
        .apply(&task(&authorized), &edits(&[("src/lib.rs", "y\n")]))
        .expect("apply");
    assert!(!workspace.candidate().join("src/deep").exists());
    assert!(workspace.candidate().join("src").is_dir());
}

/// `.ENV` and `Target/` are the left-out files on a Mac too.
#[test]
fn a_left_out_name_in_another_case_is_refused() {
    let dir = Dir::new("scope-left-out-case");
    let workspace = dirty_checkout(&dir);
    for path in ["src/.ENV", "Target/debug/x"] {
        refused(
            &workspace,
            &["src/lib.rs", path],
            &[(path, "x\n")],
            &[&format!("left_out_path: {path}")],
        );
    }
}

/// A blocker shows at most 200 characters of a path, and its size.
#[test]
fn a_long_path_is_cut_short_in_its_blocker() {
    let path = format!("src/{}.rs", "x".repeat(400));
    let blockers = super::refusals(&task(&["src/lib.rs"]), &edits(&[(&path, "x")]));
    assert_eq!(
        blockers,
        vec![format!(
            "unauthorized_path: {}... ({} bytes)",
            &path[..200],
            path.len()
        )]
    );
}
