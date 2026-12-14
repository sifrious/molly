//! A commit of a real repository becomes the frozen base of a run.

use std::os::unix::fs::{PermissionsExt as _, symlink};

use super::super::*;
use crate::testing::Dir;
use crate::workspace;

/// Run Git in a repository of a person, and give its first line.
pub(super) fn ask(repo: &Path, step: &[&str]) -> String {
    let person = ["-c", "user.name=p", "-c", "user.email=p@localhost"];
    let said = git(repo, &[&person[..], step].concat()).expect("git");
    said.lines().next().unwrap_or_default().to_owned()
}

pub(super) fn write(repo: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = repo.join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
        std::fs::write(path, text).expect("write");
    }
}

/// Commit every file there is, also one that `.gitignore` names, and give the id.
pub(super) fn commit(repo: &Path) -> String {
    ask(repo, &["add", "-A", "--force"]);
    ask(repo, &["commit", "-q", "-m", "work"]);
    ask(repo, &["rev-parse", "HEAD"])
}

/// A repository `name` in `dir` with one commit of these files, and the id of the commit.
pub(super) fn repository(dir: &Dir, name: &str, files: &[(&str, &str)]) -> (PathBuf, String) {
    let repo = dir.0.join(name);
    std::fs::create_dir_all(&repo).expect("mkdir");
    ask(&repo, &["init", "-q", "-b", "main"]);
    write(&repo, files);
    let id = commit(&repo);
    (repo, id)
}

/// Freeze the commit. Gives the copy, the base and the files that were left out.
pub(super) fn frozen(dir: &Dir, repo: &Path, id: &str) -> (PathBuf, String, Vec<String>) {
    let trusted = dir.0.join(format!("trusted-{id}"));
    let (base, missing) = materialize(repo, id, &trusted).expect("a base");
    (trusted, base, missing)
}

/// Why the commit cannot be frozen, without the repository that begins the text.
pub(super) fn refused(dir: &Dir, repo: &Path, id: &str) -> String {
    let trusted = dir.0.join("refused");
    let error = materialize(repo, id, &trusted).expect_err("refused");
    let error = error.to_string();
    let begin = format!("repo {}: ", repo.display());
    error.strip_prefix(&begin).unwrap_or(&error).to_owned()
}

pub(super) fn tree(repo: &Path, id: &str) -> String {
    ask(repo, &["rev-parse", &format!("{id}^{{tree}}")])
}

/// The commit itself, without its times. `git log` would not show a parent that is missing.
fn about(repo: &Path, id: &str) -> String {
    let text = git(repo, &["cat-file", "commit", id]).expect("a commit");
    let line = |line: &str| {
        line.rsplit_once("> ")
            .map_or(line, |(who, _)| who)
            .to_owned()
    };
    text.lines().map(line).collect::<Vec<_>>().join("\n")
}

/// Every entry below a directory: its path, its time and its bytes.
pub(super) fn entries(dir: &Path) -> Vec<(PathBuf, std::time::SystemTime, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).expect("a directory") {
        let path = entry.expect("an entry").path();
        let changed = path.symlink_metadata().and_then(|meta| meta.modified());
        let bytes = std::fs::read(&path).unwrap_or_default();
        if path.is_dir() {
            found.extend(entries(&path));
        }
        found.push((path, changed.expect("a time"), bytes));
    }
    found.sort();
    found
}

#[test]
fn the_base_is_the_commit_without_its_history_and_the_repository_stays_as_it_is() {
    let dir = Dir::new("revision-base");
    let (repo, first) = repository(&dir, "real", &[("a.rs", "one"), ("b/c.rs", "c")]);
    write(&repo, &[("a.rs", "two")]);
    commit(&repo);
    write(
        &repo,
        &[("a.rs", "three"), ("staged.rs", ""), ("new.rs", "")],
    );
    ask(&repo, &["add", "staged.rs"]);
    let before = entries(&repo);

    let (trusted, base, missing) = frozen(&dir, &repo, &first);

    assert!(
        entries(&repo) == before,
        "the run wrote into the repository"
    );
    assert_eq!(tree(&trusted, &base), tree(&repo, &first));
    assert_eq!(missing, Vec::<String>::new());
    assert_eq!(ask(&trusted, &["rev-parse", "HEAD"]), base);
    assert_eq!(ask(&trusted, &["symbolic-ref", "HEAD"]), "refs/heads/base");
    assert!(!about(&trusted, &base).contains("parent "), "no history");
    let text = std::fs::read_to_string(trusted.join("a.rs")).expect("a.rs");
    assert_eq!(text, "one");
    assert!(!trusted.join("new.rs").exists() && !trusted.join("staged.rs").exists());
}

/// None of these files would keep its bytes, or its place, on the way through `git add`. The
/// name with `ü` is written as one character and as two.
#[test]
fn every_file_comes_with_the_bytes_and_the_mode_that_the_commit_has() {
    let dir = Dir::new("revision-bytes");
    let windows = "a\r\nb\r\n";
    let (repo, _) = repository(
        &dir,
        "real",
        &[
            ("auto.txt", windows),
            ("raw.bat", windows),
            ("run.sh", "#!/bin/sh\n"),
        ],
    );
    let program = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(repo.join("run.sh"), program).expect("mode");
    write(
        &repo,
        &[
            (
                ".gitattributes",
                "auto.txt text=auto\nraw.bat -text\ndocs export-ignore\nid.txt ident\n*.dat filter=lfs\n",
            ),
            (".gitignore", "*.log\n"),
            ("big.dat", "version https://git-lfs.github.com/spec/v1\n"),
            ("docs/a.md", "docs"),
            ("id.txt", "$Id$\n"),
            ("kept.log", "ignored, and in the commit"),
            ("one/\u{fc}.rs", "one character"),
            ("two/u\u{308}.rs", "two characters"),
            ("a\tb \"c\".rs", "a name"),
        ],
    );
    let id = commit(&repo);

    let (trusted, base, _) = frozen(&dir, &repo, &id);

    assert_eq!(tree(&trusted, &base), tree(&repo, &id));
    let listed = git(&trusted, &["ls-files", "--eol", "auto.txt"]).expect("eol");
    assert!(
        listed.starts_with("i/crlf"),
        "this file is one that Git would change: {listed}"
    );
    assert!(trusted.join("kept.log").is_file() && trusted.join("docs/a.md").is_file());
    let mode = trusted
        .join("run.sh")
        .metadata()
        .expect("run.sh")
        .permissions()
        .mode();
    assert_eq!(mode & 0o111, 0o111);
}

/// The rules are the same, whether the files come from a directory or from a commit.
#[test]
fn a_directory_and_a_commit_give_the_same_base() {
    let dir = Dir::new("revision-same");
    let files = [
        (".env", "A=b"),
        (".env.testing", ""),
        ("app/.env", "C=d"),
        ("src/lib.rs", "a"),
        ("src/target/deep/a.rs", "b"),
        ("target/debug/a", "c"),
        ("vendor/acme/target/a.php", "d"),
        ("vendor/acme/.env", "e"),
    ];
    let (repo, _) = repository(&dir, "real", &files);
    symlink("../src", repo.join("vendor/local")).expect("a link");
    let id = commit(&repo);
    let (trusted, base, missing) = frozen(&dir, &repo, &id);
    assert_eq!(
        missing,
        [
            ".env",
            "app/.env",
            "src/target/deep/a.rs",
            "target/debug/a",
            "vendor/acme/.env",
            "vendor/local"
        ]
    );

    let named = [".env", "app/.env", "vendor/acme/.env", "vendor/local"].map(PathBuf::from);
    assert_eq!(worth_a_word(&missing), named, "and not the build output");

    std::fs::remove_dir_all(repo.join(".git")).expect("now it is a directory");
    let copy = dir.0.join("copy");
    let other = workspace::materialize(&repo, &copy).expect("a base");
    assert_eq!(tree(&trusted, &base), tree(&copy, &other));
    assert_eq!(about(&trusted, &base), about(&copy, &other));
}

/// The directory of a run stays for a long time. Not even its objects have the value.
#[test]
fn a_committed_dotenv_file_is_nowhere_in_the_copy() {
    let dir = Dir::new("revision-dotenv");
    let files = [(".env", "KEY=value"), ("a.rs", "a"), ("target/b", "b")];
    let (repo, id) = repository(&dir, "real", &files);
    let (trusted, _, _) = frozen(&dir, &repo, &id);

    let has = |path: &str| {
        let object = ask(&repo, &["rev-parse", &format!("{id}:{path}")]);
        git(&trusted, &["cat-file", "-e", &object]).is_ok()
    };
    assert_eq!(
        (has("a.rs"), has(".env"), has("target/b")),
        (true, false, false)
    );
    assert!(
        git(&trusted, &["cat-file", "-e", &id]).is_err(),
        "nor the commit"
    );
}

/// Together these paths are longer than the 1 MB that a command line can have on a Mac.
#[test]
fn a_commit_can_have_more_build_output_than_a_command_line_has_room_for() {
    let dir = Dir::new("revision-many");
    let long = ["d".repeat(250), "e".repeat(250)].join("/");
    let names: Vec<String> = (0..2100).map(|n| format!("target/{long}/{n}")).collect();
    let mut files: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "")).collect();
    files.push(("a.rs", "a"));
    let (repo, id) = repository(&dir, "real", &files);
    let (trusted, _, missing) = frozen(&dir, &repo, &id);
    assert_eq!(missing.len(), 2100);
    assert_eq!(git(&trusted, &["ls-files"]).expect("files"), "a.rs\n");
}

/// Two files that are one on the disk of a Mac, and a file that Git writes with other line ends
/// than the commit has. The verifier would say that the candidate changed them.
#[test]
fn a_commit_that_this_disk_cannot_hold_is_refused() {
    let dir = Dir::new("revision-disk");
    let expected = |path: &str| {
        format!(
            "{path} is not on this disk as the commit has it, so every patch would seem to change it. Leave out revision, and give the task a copy of the repository."
        )
    };
    let (repo, _) = repository(&dir, "lines", &[("a/b.txt", "a\r\nb\r\n"), ("z.rs", "")]);
    write(&repo, &[(".gitattributes", "*.txt text\n")]);
    ask(&repo, &["add", ".gitattributes"]);
    ask(&repo, &["commit", "-q", "-m", "attributes"]);
    let id = ask(&repo, &["rev-parse", "HEAD"]);
    assert_eq!(refused(&dir, &repo, &id), expected("a/b.txt"));

    let (repo, _) = repository(&dir, "letters", &[("one", "1"), ("two", "2")]);
    if !repo.join("ONE").exists() {
        return; // This disk knows both names.
    }
    let [one, two] = ["one", "two"].map(|file| ask(&repo, &["rev-parse", &format!("HEAD:{file}")]));
    for (object, path) in [(one, "src/Lib.rs"), (two, "src/lib.rs")] {
        let entry = format!("100644,{object},{path}");
        ask(
            &repo,
            &[
                "-c",
                "core.ignorecase=false",
                "update-index",
                "--add",
                "--cacheinfo",
                &entry,
            ],
        );
    }
    ask(&repo, &["commit", "-q", "-m", "letters"]);
    let id = ask(&repo, &["rev-parse", "HEAD"]);
    std::fs::remove_dir_all(dir.0.join("refused")).expect("the first one");
    assert_eq!(refused(&dir, &repo, &id), expected("src/Lib.rs"));
}

/// Git believes the times in its index when the index is newer than the files by a second, as after
/// a checkout that takes long. A checkout in a test is quick, so the time is set here.
#[test]
fn a_file_is_compared_also_after_a_checkout_that_takes_long() {
    let dir = Dir::new("revision-slow");
    let (repo, _) = repository(&dir, "real", &[("a.txt", "a\r\nb\r\n"), ("b.rs", "")]);
    write(&repo, &[(".gitattributes", "*.txt text\n")]);
    ask(&repo, &["add", ".gitattributes"]);
    ask(&repo, &["commit", "-q", "-m", "attributes"]);
    ask(&repo, &["reset", "-q", "--hard"]);
    let index = std::fs::File::options()
        .write(true)
        .open(repo.join(".git/index"));
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(10);
    index
        .expect("the index")
        .set_modified(later)
        .expect("a time");

    let diff = git(&repo, &["diff", "--name-only"]).expect("diff");
    assert_eq!(diff, "", "Git alone does not see it");
    let changed = changed_file(&repo, "HEAD").expect("an answer");
    assert_eq!(changed.as_deref(), Some("a.txt"));
}

#[test]
fn a_link_in_the_commit_is_refused_with_its_path() {
    let dir = Dir::new("revision-link");
    let (repo, _) = repository(&dir, "real", &[("a.rs", "a")]);
    symlink("a.rs", repo.join("b.rs")).expect("a link");
    let id = commit(&repo);
    let said = refused(&dir, &repo, &id);
    assert!(
        said.starts_with("b.rs is a link in this commit, "),
        "{said}"
    );
    assert!(!dir.0.join("refused").exists(), "nothing is made");
}

#[test]
fn only_the_owner_can_read_the_first_copy_and_it_goes_away() {
    let scratch = Scratch::new().expect("a directory");
    let path = scratch.0.clone();
    assert_eq!(
        path.metadata().expect("there").permissions().mode() & 0o777,
        0o700
    );
    write(&path, &[("repository/a", "a")]);
    drop(scratch);
    assert!(!path.exists());
}
