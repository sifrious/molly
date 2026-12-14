//! What the copy of the frozen base has, and what keeps it from being made.

use std::os::unix::fs::MetadataExt as _;

use super::*;
use crate::git;
use crate::testing::{Repository, write};

/// The frozen base of the repository, copied into its scratch directory.
fn copy(repository: &Repository, revision: &str) -> Result<Base, String> {
    let to = repository.scratch().join("repository");
    Base::copy(&repository.path(), revision, to)
}

/// Why there is no copy.
fn refused(repository: &Repository, revision: &str) -> String {
    let error = copy(repository, revision).err().expect("an error");
    assert!(error.contains(revision), "{error}");
    error
}

fn ask(directory: &Path, question: &[&str]) -> String {
    git(directory, question)
        .expect("an answer")
        .trim()
        .to_owned()
}

/// Each file below a directory with its size, the time of its last change and its content.
fn files(directory: &Path) -> Vec<(PathBuf, u64, i64, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(directory).expect("a directory") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            let meta = std::fs::metadata(&path).expect("a file");
            let bytes = std::fs::read(&path).expect("the bytes");
            found.push((path, meta.len(), meta.mtime_nsec(), bytes));
        }
    }
    found.sort();
    found
}

#[test]
fn the_copy_has_the_frozen_commit_and_nothing_else() {
    let repository = Repository::new("base-copy", &[("a.txt", "first")]);
    let frozen = repository.commit(&[("a.txt", "frozen"), ("b/c d.txt", "two\n")]);
    let later = repository.commit(&[("a.txt", "later"), ("new.txt", "x")]);

    let base = copy(&repository, &frozen).expect("a copy");

    assert_eq!(base.commit, frozen);
    assert_eq!(base.repository, repository.scratch().join("repository"));
    let names = ["ls-tree", "-r", "-z", "--name-only", &base.commit];
    assert_eq!(ask(&base.repository, &names), "a.txt\0b/c d.txt\0");
    let content = ["show", &format!("{frozen}:a.txt")];
    assert_eq!(ask(&base.repository, &content), "frozen");
    for other in [&repository.base, &later] {
        assert!(git(&base.repository, &["cat-file", "-e", other]).is_err());
    }
    assert_eq!(ask(&base.repository, &["for-each-ref"]), "");
    assert_eq!(
        ask(&base.repository, &["rev-parse", "--is-bare-repository"]),
        "true"
    );
}

/// The settings of the repository can start programs and change what Git writes into a file.
#[test]
fn the_copy_has_no_setting_and_the_repository_stays_as_it_is() {
    let repository = Repository::new("base-settings", &[("a.txt", "one")]);
    for (name, value) in [
        ("filter.x.smudge", "sed s/one/two/"),
        ("core.autocrlf", "true"),
        ("uploadpack.hideRefs", "refs"),
        ("gc.auto", "1"),
    ] {
        git(&repository.path(), &["config", name, value]).expect("a setting");
    }
    write(
        &repository.path().join(".git/info/attributes"),
        "* filter=x\n",
    );
    let before = files(&repository.path());

    let base = copy(&repository, &repository.base).expect("a copy");

    assert!(
        files(&repository.path()) == before,
        "nothing is written there"
    );
    let settings = ask(
        &base.repository,
        &["config", "--local", "--name-only", "--list"],
    );
    for setting in settings.lines() {
        let own = setting.starts_with("core.") && setting != "core.autocrlf";
        assert!(own || setting.starts_with("extensions."), "{setting}");
    }
    assert!(!base.repository.join("info/attributes").exists());
    assert!(!base.repository.join("hooks").exists());
}

/// A worktree has its commit in the repository that it belongs to, and a caller may name a
/// directory below the top.
#[test]
fn a_worktree_and_a_directory_below_the_top_name_the_same_repository() {
    let repository = Repository::new("base-worktree", &[("below/a.txt", "one")]);
    let worktree = repository.scratch().join("work tree");
    let add = ["worktree", "add", "-q", "--detach"];
    git(
        &repository.path(),
        &[&add[..], &[&worktree.to_string_lossy()]].concat(),
    )
    .expect("add");
    write(&worktree.join("below/b.txt"), "two");
    git(&worktree, &["add", "-A"]).expect("git add");
    let name = ["-c", "user.name=t", "-c", "user.email=t@localhost"];
    git(
        &worktree,
        &[&name[..], &["commit", "-q", "--no-gpg-sign", "-m", "x"]].concat(),
    )
    .expect("git commit");
    let commit = ask(&worktree, &["rev-parse", "HEAD"]);

    for (from, to) in [(worktree.clone(), "one"), (worktree.join("below"), "two")] {
        let base = Base::copy(&from, "HEAD", repository.scratch().join(to)).expect("a copy");
        assert_eq!(base.commit, commit);
        let content = ["show", &format!("{commit}:below/b.txt")];
        assert_eq!(ask(&base.repository, &content), "two");
    }
}

#[test]
fn a_tag_stands_for_its_commit() {
    let repository = Repository::new("base-tag", &[("a.txt", "one")]);
    let name = ["-c", "user.name=t", "-c", "user.email=t@localhost"];
    let tag = ["tag", "--no-sign", "-a", "-m", "x", "v1"];
    git(&repository.path(), &[&name[..], &tag[..]].concat()).expect("git tag");

    let base = copy(&repository, "v1").expect("a copy");

    assert_eq!(base.commit, repository.base);
}

#[test]
fn a_repository_with_the_longer_names_is_copied_too() {
    let repository = Repository::new("base-sha256", &[("a.txt", "one")]);
    let path = repository.path();
    std::fs::remove_dir_all(path.join(".git")).expect("remove the repository");
    git(&path, &["init", "-q", "--object-format=sha256"]).expect("git init");
    let frozen = repository.commit(&[("a.txt", "two")]);
    assert_eq!(frozen.len(), 64);

    let base = copy(&repository, &frozen).expect("a copy");

    assert_eq!(base.commit, frozen);
    let content = ["show", &format!("{frozen}:a.txt")];
    assert_eq!(ask(&base.repository, &content), "two");
}

#[test]
fn what_names_no_commit_is_an_error() {
    let repository = Repository::new("base-none", &[("a.txt", "one")]);
    let nowhere = "0123456789012345678901234567890123456789";
    for revision in [
        nowhere,
        "no-branch",
        "--all",
        "",
        "HEAD:a.txt",
        "HEAD^{tree}",
    ] {
        refused(&repository, revision);
        std::fs::remove_dir_all(repository.scratch()).ok();
    }
    let no_repository = repository.scratch();
    std::fs::create_dir_all(&no_repository).expect("a directory");
    assert!(Base::copy(&no_repository, "HEAD", no_repository.join("copy")).is_err());
}

/// The name of the object of a file of the frozen base, and the path of that object.
fn object(repository: &Repository, file: &str) -> (String, PathBuf) {
    let name = ask(&repository.path(), &["rev-parse", &format!("HEAD:{file}")]);
    let (directory, rest) = name.split_at(2);
    let path = format!(".git/objects/{directory}/{rest}");
    let path = repository.path().join(path);
    (name, path)
}

/// The file of an object can have the bytes of another one. A checkout does not compute the name
/// again, so a candidate could meet other tests than the ones of the base.
#[test]
fn an_object_whose_bytes_do_not_have_its_name_is_an_error() {
    let files = [
        ("tests/a.rs", "assert!(right());\n"),
        ("b.rs", "assert!(true);\n"),
    ];
    let repository = Repository::new("base-forged", &files);
    let (name, right) = object(&repository, "tests/a.rs");
    let (_, other) = object(&repository, "b.rs");
    std::fs::remove_file(&right).expect("remove the object");
    std::fs::copy(other, &right).expect("the bytes of the other object");

    let error = refused(&repository, &repository.base);

    assert!(error.contains(&name), "{error}");
}

/// A repository with missing objects can name a program that brings them. It does not start.
#[test]
fn a_missing_object_is_an_error_and_starts_no_program() {
    let repository = Repository::new("base-missing", &[("a.txt", "one"), ("b.txt", "two")]);
    std::fs::remove_file(object(&repository, "b.txt").1).expect("remove the object");
    let started = repository.scratch().join("started");
    let program = format!("ext::touch {}", started.to_string_lossy());
    for (name, value) in [
        ("core.repositoryFormatVersion", "1"),
        ("extensions.partialClone", "origin"),
        ("remote.origin.promisor", "true"),
        ("remote.origin.url", program.as_str()),
        ("protocol.ext.allow", "always"),
    ] {
        git(&repository.path(), &["config", name, value]).expect("a setting");
    }
    std::fs::create_dir_all(repository.scratch()).expect("the scratch directory");

    refused(&repository, &repository.base);
    assert!(!started.exists());

    // So that the test notices when Git could not start the program anyway.
    git(&repository.path(), &["cat-file", "-p", "HEAD:b.txt"]).expect_err("no object");
    assert!(started.exists(), "the program is one that Git starts");
}
