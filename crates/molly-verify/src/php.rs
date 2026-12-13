//! What the commands of a PHP task need besides a checkout: the packages in `vendor/`, an
//! empty home directory, and the number of tests that the frozen base has.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::cases::{Case, reported};
use crate::checkout::Checkout;
use crate::command::Scrubber;
use crate::listing::list_cases;
use crate::packages::copy_vendor;
use crate::protected::protected_files;
use crate::runner::{Php, TestRunner, needs_vendor, test_runner};
use crate::{Request, Run, VerificationCommand};

/// The number of cases of each protected class, for each test runner that the task uses. The
/// key is the program, such as `vendor/bin/pest`.
pub(crate) type Counts = BTreeMap<String, BTreeMap<String, usize>>;

/// Why a task cannot be verified: the name of the check, and the blocker.
pub(crate) type Refusal = (&'static str, String);

/// Bring `vendor/` into the workspace, and count the protected tests in a checkout of their
/// own, which the candidate never touches. Does nothing when no command runs a program from
/// `vendor/`. Has to run before any command of the task.
pub(crate) fn prepare(
    request: &Request<'_>,
    workspace: &Path,
    scrub: &Scrubber,
    run: &mut Run,
) -> Result<Counts, Refusal> {
    if !request
        .task
        .verification
        .iter()
        .any(|command| needs_vendor(&command.cmd))
    {
        return Ok(Counts::new());
    }
    std::fs::create_dir_all(request.scratch.join("home"))
        .map_err(|error| ("vendor", format!("io: {error}")))?;
    let left_out = bring_vendor(request, workspace)?;
    run.pass("vendor", json!({"left_out": left_out}));
    let runs = php_runs(request);
    if runs.is_empty() {
        return Ok(Counts::new());
    }
    let files = protected_files(request, ".php")
        .map_err(|error| ("protected_tests", format!("tests_not_listed: {error}")))?;
    if files.is_empty() {
        return Ok(Counts::new());
    }
    let counts = count(request, &runs, &files, scrub)?;
    run.pass("protected_tests", json!(&counts));
    Ok(counts)
}

/// The program, its kind and the command, for each command of the task that runs Pest or
/// PHPUnit.
fn php_runs<'a>(request: &Request<'a>) -> Vec<(&'a str, Php, &'a VerificationCommand)> {
    request
        .task
        .verification
        .iter()
        .filter_map(
            |command| match (command.cmd.first(), test_runner(&command.cmd)) {
                (Some(word), Some(TestRunner::Php(php))) => Some((word.as_str(), php, command)),
                _ => None,
            },
        )
        .collect()
}

/// Count the protected tests in the frozen base, once for each program that the task uses.
fn count(
    request: &Request<'_>,
    runs: &[(&str, Php, &VerificationCommand)],
    files: &[String],
    scrub: &Scrubber,
) -> Result<Counts, Refusal> {
    let mut counts = Counts::new();
    let base = Checkout::new(request, "base")
        .map_err(|error| ("protected_tests", format!("workspace_unavailable: {error}")))?;
    bring_vendor(request, base.path())?;
    for (word, php, command) in runs {
        let word = *word;
        let php = *php;
        let command = *command;
        if counts.contains_key(word) {
            continue;
        }
        let cases = list_cases(base.path(), request.scratch, command, php, files, scrub)
            .map_err(|error| ("protected_tests", error))?;
        counts.insert(word.to_owned(), cases);
    }
    Ok(counts)
}

/// Copy the repository's `vendor/` into a checkout, reporting which files were left out.
fn bring_vendor(request: &Request<'_>, checkout: &Path) -> Result<Vec<PathBuf>, Refusal> {
    copy_vendor(&request.repo.join("vendor"), &checkout.join("vendor")).map_err(|error| {
        (
            "vendor",
            format!(
                "vendor_unavailable: vendor/ of the repository cannot be copied ({error}); run composer install there"
            ),
        )
    })
}

/// The cases in the report that a run wrote to `file`. A name can hold a path of this
/// machine, so it goes through `scrub`.
pub(crate) fn read_report(file: &Path, scrub: &Scrubber) -> Result<Vec<Case>, String> {
    let bytes = std::fs::read(file).unwrap_or_default();
    let mut cases = reported(&bytes)?;
    for case in &mut cases {
        case.name = scrub.clean(case.name.as_bytes());
    }
    Ok(cases)
}

#[cfg(test)]
mod tests;
