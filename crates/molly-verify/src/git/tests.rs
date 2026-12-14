//! What a git command gets from its surroundings.

use std::time::Instant;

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

/// A Git before 2.32 knows no variable for the settings of the person. It looks for them at home.
#[test]
fn git_has_no_home_and_gets_these_variables() {
    let scratch = scratch_dir("home");
    std::fs::create_dir_all(&scratch).expect("mkdir");
    let seen = git(&scratch, &["-c", "alias.seen=!env", "seen"]).expect("the environment");
    let _ = std::fs::remove_dir_all(&scratch);
    for line in [
        "HOME=/dev/null",
        "XDG_CONFIG_HOME=/dev/null",
        "GIT_CONFIG_NOSYSTEM=1",
        "GIT_ATTR_NOSYSTEM=1",
        "GIT_NO_REPLACE_OBJECTS=1",
    ] {
        assert!(seen.lines().any(|seen| seen == line), "{line} in {seen}");
    }
    assert!(!seen.contains("GIT_CONFIG_GLOBAL="), "{seen}");
}

/// A shell in the place of Git.
fn shell(script: &str) -> Command {
    let mut command = Command::new("sh");
    command.args(["-c", script]);
    command
}

/// Whether there is a process with this number.
fn runs(pid: &str) -> bool {
    let asked = Command::new("kill").args(["-0", pid]).output();
    asked.expect("kill").status.success()
}

/// It says nothing about the candidate, so it must not look like an answer of Git.
#[test]
fn a_command_that_takes_too_long_is_stopped_with_everything_that_it_started() {
    let scratch = scratch_dir("limit");
    std::fs::create_dir_all(&scratch).expect("mkdir");
    let pids = scratch.join("pids");
    let script = format!(
        "sleep 60 & echo $! $$ > '{}'; echo half; wait",
        pids.display()
    );
    let started = Instant::now();
    let error = output_within(shell(&script), Duration::from_secs(1)).expect_err("too late");
    assert!(started.elapsed() < Duration::from_secs(30));
    let message = "Git took longer than 1 seconds and was stopped".to_owned();
    assert_eq!(error, GitError::NoAnswer(message));

    let pids = std::fs::read_to_string(&pids).expect("the processes");
    let pids: Vec<&str> = pids.split_whitespace().collect();
    assert_eq!(pids.len(), 2);
    while pids.iter().any(|pid| runs(pid)) {
        assert!(started.elapsed() < Duration::from_secs(30), "{pids:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = std::fs::remove_dir_all(&scratch);
}

/// A checkout of 60,000 files took 15 seconds. A slow disk must not look like no answer.
#[test]
fn the_limit_is_far_above_what_git_needs() {
    assert!(LIMIT >= Duration::from_secs(300));
}

#[test]
fn an_error_that_git_gives_is_another_one_than_no_git() {
    let scratch = scratch_dir("refused");
    std::fs::create_dir_all(&scratch).expect("mkdir");
    let error = git(&scratch, &["rev-parse", "--git-dir"]).expect_err("no repository");
    let GitError::Refused(message) = &error else {
        panic!("{error:?}");
    };
    assert!(
        message.starts_with("fatal: not a git repository"),
        "{message}"
    );
    assert_eq!(&error.to_string(), message);
    assert_eq!(&String::from(error.clone()), message);
    let _ = std::fs::remove_dir_all(&scratch);

    let refused = output_within(shell("echo out; echo ' no ' >&2; exit 1"), LIMIT);
    assert_eq!(refused, Err(GitError::Refused("no".to_owned())));

    let missing = Command::new("/nowhere/git");
    let error = output_within(missing, LIMIT).expect_err("no such program");
    assert!(
        matches!(&error, GitError::NoAnswer(message) if !message.is_empty()),
        "{error:?}"
    );
}

/// The computer can end any process when its memory is full. Git said nothing then.
#[test]
fn a_command_that_a_signal_ended_gave_no_answer() {
    let error = output_within(shell("echo no >&2; kill -9 $$"), LIMIT).expect_err("a signal");
    let message = "Git was stopped by signal 9".to_owned();
    assert_eq!(error, GitError::NoAnswer(message));
}

/// A pipe holds 64 KB. Git waits when nobody reads the rest.
#[test]
fn the_whole_output_is_read_and_git_cannot_ask_for_anything() {
    let much = "head -c 300000 /dev/zero >&2; head -c 300000 /dev/zero";
    let output = output_within(shell(much), LIMIT).expect("the output");
    assert_eq!(output.len(), 300_000);
    assert_eq!(output_within(Command::new("cat"), LIMIT), Ok(Vec::new()));
}
