//! Which variables of the environment a git command gets, and what the verifier reads with it.

use crate::scope::protected_changes;
use crate::{Request, Task, git, git_may_see, scratch_dir};

mod php;

/// Every variable of Git can lead a command away from its own directory, also one that this
/// list does not know.
#[test]
fn git_does_not_see_what_leads_to_another_repository() {
    for variable in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_PREFIX",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_NAMESPACE",
        "GIT_TEMPLATE_DIR",
        "GIT_EXTERNAL_DIFF",
        "GIT_CONFIG",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_KEY_0",
        "GIT_CONFIG_VALUE_0",
        "GIT_CONFIG_GLOBAL",
        "GIT_CONFIG_SYSTEM",
        "GIT_CONFIG_NOSYSTEM",
        "GIT_AUTHOR_NAME",
        "GIT_AUTHOR_EMAIL",
        "GIT_COMMITTER_NAME",
        "GIT_DATE_X",
        "GIT_SOMETHING_NEW",
    ] {
        assert!(!git_may_see(variable), "{variable}");
    }
}

/// The dates of a commit name nothing.
#[test]
fn git_sees_the_dates_and_all_that_is_not_about_git() {
    for variable in [
        "GIT_AUTHOR_DATE",
        "GIT_COMMITTER_DATE",
        "GITHUB_TOKEN",
        "MY_GIT_DIR",
        "git_dir",
        "GIT",
        "PATH",
        "HOME",
    ] {
        assert!(git_may_see(variable), "{variable}");
    }
}

/// What Git would read for every repository: the files of the person, of the computer, and one
/// that Apple keeps in its developer tools.
#[test]
fn git_reads_no_settings_from_outside_the_repository() {
    let scratch = scratch_dir("settings");
    std::fs::create_dir_all(&scratch).expect("mkdir");
    let settings = git(&scratch, &["config", "--list", "--show-origin"]).expect("settings");
    let attributes = git(&scratch, &["var", "GIT_ATTR_SYSTEM"]);
    let _ = std::fs::remove_dir_all(&scratch);
    assert!(!settings.contains("file:"), "{settings}");
    assert!(attributes.is_err(), "{attributes:?}");
}

/// A computer can store a letter with dots as one character or as two. Git takes the name that is
/// on the disk, whatever `git init` wrote into the settings on a Mac, and shows its letters.
#[test]
fn git_takes_a_name_as_it_is_on_the_disk() {
    let scratch = scratch_dir("as-it-is");
    std::fs::create_dir_all(&scratch).expect("mkdir");
    git(&scratch, &["init", "-q"]).expect("git init");
    let setting = ["config", "core.precomposeunicode", "true"];
    git(&scratch, &setting).expect("git config");
    for name in ["gr\u{fc}n", "mu\u{308}de"] {
        std::fs::write(scratch.join(name), "text\n").expect("write");
        git(&scratch, &["add", "--", name]).expect("git add");
    }
    git(&scratch, &["add", "-A"]).expect("git add");
    let names = git(&scratch, &["ls-files"]).expect("the names");
    let patch = git(&scratch, &["diff", "--cached"]).expect("the patch");
    let _ = std::fs::remove_dir_all(&scratch);
    assert_eq!(names, "gr\u{fc}n\nmu\u{308}de\n");
    assert!(patch.contains("\n+++ b/gr\u{fc}n\n"), "{patch}");
    assert!(patch.contains("\n+++ b/mu\u{308}de\n"), "{patch}");
}

/// A patch of a protected file is refused for its path before, so no patch gets this far. It is
/// the last look at these files before a command runs.
#[test]
fn a_protected_file_that_is_not_as_it_was_at_the_base_is_named() {
    let scratch = scratch_dir("protected");
    let (repo, workspace) = (scratch.join("repo"), scratch.join("workspace"));
    std::fs::create_dir_all(&repo).expect("mkdir");
    for name in ["changed", "gone", "kept", "link", "open"] {
        std::fs::write(repo.join(name), name).expect("write");
    }
    let run = |step: &[&str]| git(&repo, step).expect("git").trim().to_owned();
    let commit = || {
        run(&["add", "-A"]);
        let person = ["-c", "user.name=t", "-c", "user.email=t@localhost"];
        let quiet = ["-c", "commit.gpgsign=false", "commit", "-q", "-m", "t"];
        run(&[&person[..], &quiet].concat());
        run(&["rev-parse", "HEAD"])
    };
    run(&["init", "-q"]);
    let base = commit();
    // The branch went on after the base. Only the base counts.
    std::fs::write(repo.join("changed"), "altered").expect("write");
    commit();
    let path = workspace.to_string_lossy();
    run(&["worktree", "add", "-q", "--detach", &path, &base]);
    let task = Task {
        id: "t".to_owned(),
        authorized_files: Vec::new(),
        protected: ["changed", "gone", "kept", "link"]
            .map(str::to_owned)
            .to_vec(),
        required_tests: None,
        verification: Vec::new(),
    };
    let request = Request {
        repo: &repo,
        frozen_base: &base,
        candidate_base: &base,
        diff: b"",
        task: &task,
        scratch: &scratch,
    };
    assert_eq!(protected_changes(&request, &workspace), Ok(4));

    std::fs::write(workspace.join("changed"), "altered").expect("write");
    std::fs::write(workspace.join("open"), "other").expect("write");
    std::fs::remove_file(workspace.join("gone")).expect("remove");
    std::fs::remove_file(workspace.join("link")).expect("remove");
    std::os::unix::fs::symlink(repo.join("link"), workspace.join("link")).expect("link");
    assert_eq!(
        protected_changes(&request, &workspace),
        Err(["changed", "gone", "link"]
            .map(|name| format!("protected_changed: {name}"))
            .to_vec())
    );
    let _ = std::fs::remove_dir_all(&scratch);
}
