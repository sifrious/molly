//! Which variables of the environment a git command gets.

use super::git_may_see;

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
        "GIT_CONFIG_GLOBAL_X",
        "GIT_AUTHOR_NAME",
        "GIT_AUTHOR_EMAIL",
        "GIT_COMMITTER_NAME",
        "GIT_DATE_X",
        "GIT_SOMETHING_NEW",
    ] {
        assert!(!git_may_see(variable), "{variable}");
    }
}

/// The dates of a commit name nothing. The settings files are the choice of the person: without
/// these three, a run would read the settings in the home directory again, for example one that
/// signs each commit and asks for a passphrase.
#[test]
fn git_sees_the_dates_the_choice_of_settings_files_and_all_that_is_not_about_git() {
    for variable in [
        "GIT_AUTHOR_DATE",
        "GIT_COMMITTER_DATE",
        "GIT_CONFIG_GLOBAL",
        "GIT_CONFIG_SYSTEM",
        "GIT_CONFIG_NOSYSTEM",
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
