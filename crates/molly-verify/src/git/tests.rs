//! What a git command gets from its surroundings.

use super::*;
use crate::scratch_dir;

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
