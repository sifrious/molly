//! The packages of the folder come into the run when they are the ones of the commit.

use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};

use super::*;
use crate::Task;
use crate::testing::Dir;

const PEST: &str = "vendor/bin/pest";
const A_COPY: &str =
    "Leave out revision, and give the task a copy of the repository with its vendor/.";
const INSTALL: &str = "Check out this commit, here or in a worktree, run composer install there, and name that directory in repo.";

fn write(dir: &Path, files: &[(&str, &[u8])]) {
    for (path, text) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
        std::fs::write(path, text).expect("write");
    }
}

/// The folder of a person and the checkout of a commit, which both have version 1.2.0 of one
/// package. The name of the folder has a space in it.
fn folder_and_checkout(dir: &Dir) -> (PathBuf, PathBuf) {
    let (repo, trusted) = (dir.0.join("my project"), dir.0.join("trusted"));
    let tool = [package("acme/tool", "1.2.0", Some("aa11"))];
    let list = installed(&tool);
    write(
        &repo,
        &[
            ("composer.lock", b"another branch"),
            ("vendor/composer/installed.json", &list),
            ("vendor/acme/tool/src/Tool.php", b"<?php // tool"),
            (PEST, b"#!/bin/sh\n"),
        ],
    );
    write(&trusted, &[("composer.lock", &lock(&tool, &[]))]);
    (repo, trusted)
}

/// Every entry below a directory, by its path in it, with what it holds. Follows no link.
fn entries(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(next) = open.pop() {
        for entry in std::fs::read_dir(&next).expect("a directory") {
            let path = entry.expect("an entry").path();
            let inside = path.strip_prefix(dir).expect("inside").to_path_buf();
            if path.is_symlink() {
                let target = std::fs::read_link(&path).expect("a link");
                found.insert(inside, target.display().to_string().into_bytes());
            } else if path.is_dir() {
                open.push(path);
                found.insert(inside, Vec::new());
            } else {
                found.insert(inside, std::fs::read(&path).unwrap_or_default());
            }
        }
    }
    found
}

/// Why these packages are refused. Nothing is copied then, the folder stays as it is, and the
/// preflight of the run ends it with the code of the problem (MME-9774).
fn refused(repo: &Path, trusted: &Path) -> String {
    refused_with(repo, trusted).1
}

/// The code and the sentence of the refusal.
fn refused_with(repo: &Path, trusted: &Path) -> (Code, String) {
    let before = (entries(repo), entries(trusted));
    bring(repo, trusted, PEST).expect("no copy, and no error");
    assert_eq!(
        (entries(repo), entries(trusted)),
        before,
        "nothing was copied"
    );
    compare(repo, trusted).expect_err("refused")
}

/// Another branch can be checked out in the folder, with a lock that names other packages.
#[test]
fn the_packages_come_when_they_are_the_ones_of_the_commit() {
    let dir = Dir::new("packages-same");
    let (repo, trusted) = folder_and_checkout(&dir);
    let program = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(repo.join(PEST), program).expect("mode");
    let before = entries(&repo);

    bring(&repo, &trusted, PEST).expect("the same packages");

    assert!(entries(&repo) == before, "the run wrote into the folder");
    assert_eq!(
        entries(&trusted.join("vendor")),
        entries(&repo.join("vendor"))
    );
    let mode = std::fs::metadata(trusted.join(PEST)).expect("pest");
    assert_eq!(mode.permissions().mode() & 0o777, 0o755);
}

#[test]
fn other_packages_are_refused_with_what_differs_and_what_to_do() {
    let dir = Dir::new("packages-other");
    let (repo, trusted) = folder_and_checkout(&dir);
    let there = [
        package("acme/tool", "1.3.0", Some("cc33")),
        package("acme/more", "2.0.0", None),
    ];
    let list = installed(&there);
    write(&repo, &[("vendor/composer/installed.json", &list)]);
    assert_eq!(
        refused(&repo, &trusted),
        format!(
            "vendor/ does not have the packages that composer.lock of this commit names: acme/more 2.0.0 is too much, acme/tool is 1.3.0 and not 1.2.0. {INSTALL}"
        )
    );
}

/// Nothing says which packages this commit needs, so `composer install` does not help.
#[test]
fn a_commit_without_a_lock_that_can_be_read_is_refused() {
    let dir = Dir::new("packages-lock");
    let (repo, trusted) = folder_and_checkout(&dir);
    let lock = trusted.join("composer.lock");
    for (text, place) in [("", "line 1, column 0"), ("[]", "line 1, column 2")] {
        std::fs::write(&lock, text).expect("write");
        assert_eq!(
            refused(&repo, &trusted),
            format!(
                "composer.lock of this commit has no list of packages that a run can read ({place}). {A_COPY}"
            )
        );
    }
    std::fs::remove_file(&lock).expect("remove");
    assert_eq!(
        refused(&repo, &trusted),
        format!(
            "this commit has no composer.lock, so it does not say which packages it needs. {A_COPY}"
        )
    );
    std::fs::create_dir(&lock).expect("mkdir");
    assert_eq!(
        refused(&repo, &trusted),
        format!(
            "composer.lock of this commit cannot be read: Is a directory (os error 21). {A_COPY}"
        )
    );
}

/// A bare repository has no `vendor/` either.
#[test]
fn a_folder_without_a_list_of_its_packages_is_refused() {
    let dir = Dir::new("packages-installed");
    let (repo, trusted) = folder_and_checkout(&dir);
    let list = repo.join("vendor/composer/installed.json");
    let whole = std::fs::read(&list).expect("a list");
    let cut = &whole[..whole.len() / 2];
    let end = format!("line 1, column {}", cut.len());
    for (text, place) in [(&b""[..], "line 1, column 0"), (cut, end.as_str())] {
        std::fs::write(&list, text).expect("write");
        assert_eq!(
            refused(&repo, &trusted),
            format!(
                "vendor/composer/installed.json has no list of packages that a run can read ({place}). {INSTALL}"
            )
        );
    }
    std::fs::write(&list, br#"[{"name": "acme/tool"}]"#).expect("write");
    assert_eq!(
        refused(&repo, &trusted),
        format!(
            "vendor/composer/installed.json is a list that Composer 1 wrote. A run reads the list of Composer 2. {INSTALL}"
        )
    );
    for gone in [&list, &repo.join("vendor")] {
        let _ = std::fs::remove_file(gone);
        let _ = std::fs::remove_dir_all(gone);
        assert_eq!(
            refused(&repo, &trusted),
            format!(
                "vendor/composer/installed.json cannot be read: No such file or directory (os error 2). {INSTALL}"
            )
        );
    }
}

/// People do this in a worktree, and the link leads to the packages of the branch beside it. It is
/// refused also when these are the right ones today.
#[test]
fn a_vendor_that_is_a_link_is_refused_before_anything_is_compared() {
    let dir = Dir::new("packages-link");
    let (repo, trusted) = folder_and_checkout(&dir);
    let (vendor, beside) = (repo.join("vendor"), dir.0.join("beside"));
    std::fs::rename(&vendor, &beside).expect("rename");
    for target in [beside, dir.0.join("nowhere")] {
        symlink(&target, &vendor).expect("link");
        assert_eq!(
            refused(&repo, &trusted),
            format!(
                "vendor/ is a link. A run does not follow it, because it can lead to the packages of another commit. Remove the link. {INSTALL}"
            )
        );
        std::fs::remove_file(&vendor).expect("remove");
    }
}

#[test]
fn links_dotenv_files_and_git_entries_stay_out() {
    let dir = Dir::new("packages-left-out");
    let (repo, trusted) = folder_and_checkout(&dir);
    let vendor = repo.join("vendor");
    symlink("../../../elsewhere", vendor.join("acme/linked")).expect("link");
    write(
        &vendor,
        &[
            ("acme/tool/.env", b"KEY=1"),
            ("acme/tool/.git/HEAD", b"ref"),
        ],
    );
    bring(&repo, &trusted, PEST).expect("the same packages");
    let mut expected = entries(&vendor);
    expected.retain(|path, _| {
        !path.starts_with("acme/linked")
            && !path.starts_with("acme/tool/.env")
            && !path.starts_with("acme/tool/.git")
    });
    assert_eq!(entries(&trusted.join("vendor")), expected);
}

/// Nothing could be copied as it is then.
#[test]
fn a_file_that_cannot_be_copied_ends_the_run_with_the_words_of_the_disk() {
    let dir = Dir::new("packages-unreadable");
    let (repo, trusted) = folder_and_checkout(&dir);
    let file = repo.join("vendor/acme/tool/src/Tool.php");
    let nobody = std::fs::Permissions::from_mode(0o000);
    std::fs::set_permissions(&file, nobody).expect("mode");
    let error = bring(&repo, &trusted, PEST).expect_err("refused");
    assert_eq!(
        error.to_string(),
        format!(
            "repo {}: verification runs {PEST}, and vendor/ cannot be copied: Permission denied (os error 13).",
            repo.display()
        )
    );
}

/// The three facts that decide: the task names a commit, a command runs a program of Composer,
/// and the commit does not have the packages itself.
#[test]
fn the_packages_come_from_the_folder_only_when_the_commit_needs_and_lacks_them() {
    let id = "0123456789abcdef0123456789abcdef01234567";
    let own = "vendor/composer/installed.json";
    let cargo = json!({"cmd": ["cargo", "test"], "timeout_s": 1});
    let program = |name: &str| json!({"cmd": [name, "tests"], "timeout_s": 1});
    let asked = |revision: Option<&str>, commands: &[Value], base: &[&str]| {
        let task = json!({
            "id": "t", "title": "t", "description": "t", "repo": "r", "revision": revision,
            "symbols": [], "acceptance": [], "authorized_files": ["src/A.php"], "protected": [],
            "verification": commands,
        });
        let task: Task = serde_json::from_value(task).expect("a task");
        let base: Vec<String> = base.iter().map(|path| (*path).to_owned()).collect();
        from_folder(&task, &base).map(str::to_owned)
    };
    let pint = [cargo.clone(), program("vendor/bin/pint"), program(PEST)];
    for revision in [Some(id), None] {
        for commands in [&pint[..], &pint[..1]] {
            for base in [&["composer.lock", "src/A.php"][..], &["src/A.php", own]] {
                let all = revision.is_some() && commands.len() > 1 && !base.contains(&own);
                let expected = all.then(|| "vendor/bin/pint".to_owned());
                assert_eq!(asked(revision, commands, base), expected, "{base:?}");
            }
        }
    }
    // One file below vendor/ is not the list of the packages, and neither is the same path deeper.
    for file in [
        "vendor/acme/patch.php",
        "demo/vendor/composer/installed.json",
    ] {
        assert!(asked(Some(id), &pint, &[file]).is_some(), "{file}");
    }
    assert_eq!(asked(Some(id), &[program("composer")], &[]), None);
}

/// Each problem has the code that the preflight reports for it.
#[test]
fn each_problem_has_its_code() {
    let dir = Dir::new("packages-codes");
    let (repo, trusted) = folder_and_checkout(&dir);
    assert_eq!(compare(&repo, &trusted), Ok(1));

    let other = installed(&[package("acme/tool", "1.3.0", Some("cc33"))]);
    write(&repo, &[("vendor/composer/installed.json", &other)]);
    assert_eq!(refused_with(&repo, &trusted).0, Code::ComposerLockMismatch);

    std::fs::remove_file(repo.join("vendor/composer/installed.json")).expect("remove");
    assert_eq!(refused_with(&repo, &trusted).0, Code::VendorUnavailable);

    std::fs::remove_file(trusted.join("composer.lock")).expect("remove");
    assert_eq!(refused_with(&repo, &trusted).0, Code::ComposerLockMissing);
}

/// Without a commit, the copy of the folder has to have the packages of its own lock.
#[test]
fn a_copy_is_compared_with_its_own_lock() {
    let dir = Dir::new("packages-copy-lock");
    let copy = dir.0.join("copy");
    let tool = [package("acme/tool", "1.2.0", Some("aa11"))];
    write(
        &copy,
        &[
            ("composer.lock", &lock(&tool, &[])),
            ("vendor/composer/installed.json", &installed(&tool)),
        ],
    );
    assert_eq!(compare_copy(&copy), Ok(Some(1)));

    let other = installed(&[package("acme/tool", "1.3.0", Some("aa11"))]);
    write(&copy, &[("vendor/composer/installed.json", &other)]);
    assert_eq!(
        compare_copy(&copy),
        Err((
            Code::ComposerLockMismatch,
            "vendor/ does not have the packages that composer.lock names: acme/tool is 1.3.0 and not 1.2.0. Run composer install in repo.".to_owned()
        ))
    );

    std::fs::remove_file(copy.join("composer.lock")).expect("remove");
    assert_eq!(
        compare_copy(&copy),
        Ok(None),
        "nothing says which packages it needs"
    );

    std::fs::remove_dir_all(copy.join("vendor")).expect("remove");
    assert_eq!(
        compare_copy(&copy).map_err(|(code, _)| code),
        Err(Code::VendorUnavailable)
    );
}
