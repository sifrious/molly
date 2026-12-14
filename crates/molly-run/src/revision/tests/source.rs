//! The repositories that a commit can come from, and what each of them says when it cannot.

use std::os::unix::fs::PermissionsExt as _;

use super::super::*;
use super::commit::{ask, commit, entries, frozen, refused, repository, tree, write};
use crate::testing::Dir;

#[test]
fn the_commit_can_come_from_every_kind_of_repository() {
    let dir = Dir::new("revision-kinds");
    let (repo, lost) = repository(&dir, "real", &[("a.rs", "a")]);
    write(&repo, &[("a.rs", "b")]);
    ask(&repo, &["add", "-A"]);
    ask(&repo, &["commit", "-q", "--amend", "-m", "again"]);
    let id = ask(&repo, &["rev-parse", "HEAD"]);
    let at = |name: &str| dir.0.join(name);
    let [bare, linked, shared] =
        ["bare", "linked", "shared"].map(|name| at(name).display().to_string());
    ask(&repo, &["clone", "-q", "--bare", ".", &bare]);
    ask(&repo, &["clone", "-q", "--shared", ".", &shared]);
    ask(&repo, &["worktree", "add", "-q", "--detach", &linked]);
    for (from, id) in [
        ("real", &lost),
        ("bare", &id),
        ("linked", &id),
        ("shared", &id),
    ] {
        let trusted = at(&format!("{from}-copy"));
        let (base, _) = materialize(&at(from), id, &trusted).expect(from);
        assert_eq!(tree(&trusted, &base), tree(&repo, id), "{from}");
        assert!(trusted.join(".git").is_dir(), "{from}");
    }

    let other = at("sha256");
    std::fs::create_dir_all(&other).expect("mkdir");
    ask(&other, &["init", "-q", "--object-format=sha256"]);
    write(&other, &[("a.rs", "a"), (".env", "")]);
    let id = commit(&other);
    assert_eq!(id.len(), 64);
    let (trusted, base, _) = frozen(&dir, &other, &id);
    assert_eq!(base.len(), 64);
    assert_eq!(git(&trusted, &["ls-files"]).expect("files"), "a.rs\n");
}

/// The history ends at the commit of a shallow clone, so it has this one and not the one before.
#[test]
fn a_shallow_clone_is_enough_when_it_has_the_commit() {
    let dir = Dir::new("revision-shallow");
    let (repo, first) = repository(&dir, "real", &[("a.rs", "a")]);
    write(&repo, &[("a.rs", "b")]);
    let id = commit(&repo);
    let (from, to) = (format!("file://{}", repo.display()), dir.0.join("shallow"));
    let to = to.display().to_string();
    ask(&dir.0, &["clone", "-q", "--depth=1", &from, &to]);
    let shallow = dir.0.join("shallow");
    let (trusted, base, _) = frozen(&dir, &shallow, &id);
    assert_eq!(tree(&trusted, &base), tree(&repo, &id));
    let said = refused(&dir, &shallow, &first);
    assert!(said.contains(&first), "{said}");
}

/// `git replace` shows another commit under the same id. The id means the real one.
#[test]
fn a_commit_that_git_replaces_is_still_the_real_one() {
    let dir = Dir::new("revision-replace");
    let (repo, id) = repository(&dir, "real", &[("a.rs", "a")]);
    write(&repo, &[("a.rs", "b")]);
    let other = commit(&repo);
    ask(&repo, &["replace", &id, &other]);
    let (trusted, _, _) = frozen(&dir, &repo, &id);
    let text = std::fs::read_to_string(trusted.join("a.rs")).expect("a.rs");
    assert_eq!(text, "a");
}

#[test]
fn a_repository_that_nobody_can_write_to_is_enough() {
    let dir = Dir::new("revision-read-only");
    let (repo, id) = repository(&dir, "real", &[("src/a.rs", "a")]);
    let directories = || {
        let all = entries(&repo).into_iter().map(|(path, _, _)| path);
        all.chain([repo.clone()]).filter(|path| path.is_dir())
    };
    let allow = |mode: u32| {
        for path in directories() {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("mode");
        }
    };
    allow(0o555);
    let result = materialize(&repo, &id, &dir.0.join("trusted"));
    allow(0o755);
    let (base, _) = result.expect("a base");
    assert_eq!(tree(&dir.0.join("trusted"), &base), tree(&repo, &id));
}

/// `Base::copy` would take each of these.
#[test]
fn a_tag_and_a_directory_below_the_top_are_refused() {
    let dir = Dir::new("revision-names");
    let (repo, id) = repository(&dir, "real", &[("src/deep/a.rs", "a")]);
    ask(&repo, &["tag", "-a", "-m", "v", "v1"]);
    let tag = ask(&repo, &["rev-parse", "v1"]);
    assert_eq!(
        refused(&dir, &repo, &tag),
        format!("revision {tag} is the id of a tag. Give the id of its commit, {id}.")
    );
    assert_eq!(
        refused(&dir, &repo.join("src/deep"), &id),
        "this is the directory src/deep/ of a repository. With a revision a run works on the whole commit, so name the top of the repository."
    );
    assert!(!dir.0.join("refused").exists(), "nothing is made");
}

#[test]
fn what_the_repository_does_not_have_is_an_error_with_the_words_of_git() {
    let dir = Dir::new("revision-nothing");
    let (repo, _) = repository(&dir, "real", &[("a.rs", "a")]);
    let nowhere = "1".repeat(40);
    for (repo, id, expected) in [
        (repo.clone(), nowhere.clone(), nowhere.as_str()),
        (repo.clone(), tree(&repo, "HEAD"), "expected commit type"),
        (dir.0.clone(), nowhere.clone(), "not a git repository"),
        (dir.0.join("gone"), nowhere.clone(), "cannot change to"),
        (
            PathBuf::from("https://localhost/a.git"),
            nowhere.clone(),
            "cannot change to",
        ),
    ] {
        let said = refused(&dir, &repo, &id);
        assert!(said.contains(expected), "{said}");
    }
    assert!(!dir.0.join("refused").exists(), "nothing is made");
}
