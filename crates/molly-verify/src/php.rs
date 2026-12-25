//! What the commands of a PHP task need besides a checkout: the packages in `vendor/`, an
//! empty home directory, and the number of tests that the frozen base has.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::cases::{Case, reported};
use crate::checkout::Checkout;
use crate::command::Scrubber;
use crate::contain::Containment;
use crate::listing::{Listing, list_cases};
use crate::packages::{LeftOut, copy_vendor, left_out_message, left_out_packages};
use crate::runner::{Php, TestRunner, needs_vendor, test_runner};
use crate::{Request, Run, VerificationCommand};

/// What each test runner of the task says about the protected tests. The key is the program, such
/// as `vendor/bin/pest`.
pub(crate) type Listings = BTreeMap<String, Listing>;

/// Why a task cannot be verified: the name of the check, and the blocker.
pub(crate) type Refusal = (&'static str, String);

/// Bring `vendor/` into the workspace, and list the tests in the `.php` files among `files` in
/// a checkout of their own, which the candidate never touches. Does nothing when no command runs
/// a program from `vendor/`. Has to run before any command of the task.
pub(crate) fn prepare(
    request: &Request<'_>,
    vendor: &Path,
    files: &[String],
    workspace: &Path,
    scrub: &Scrubber,
    contain: &Containment,
    run: &mut Run,
) -> Result<Listings, Refusal> {
    if !request
        .task
        .verification
        .iter()
        .any(|command| needs_vendor(&command.cmd))
    {
        return Ok(Listings::new());
    }
    std::fs::create_dir_all(request.scratch.join("home"))
        .map_err(|error| ("vendor", format!("io: {error}")))?;
    let left_out = bring_vendor(vendor, workspace)?;
    let packages = left_out_packages(vendor, &workspace.join("vendor"));
    if let Some(blocker) = needed_blocker(&packages) {
        return Err(("vendor", blocker));
    }
    let mut detail = json!({"left_out": left_out});
    if !packages.is_empty() {
        let names: Vec<&str> = packages
            .iter()
            .map(|package| package.name.as_str())
            .collect();
        detail["packages_left_out"] = json!(names);
    }
    run.pass("vendor", detail);
    let runs = php_runs(request);
    if runs.is_empty() {
        return Ok(Listings::new());
    }
    let files: Vec<String> = files
        .iter()
        .filter(|file| file.ends_with(".php"))
        .cloned()
        .collect();
    if files.is_empty() {
        return Ok(Listings::new());
    }
    let listings = list(request, vendor, &runs, &files, scrub, contain)?;
    let numbers: BTreeMap<_, _> = listings
        .iter()
        .map(|(word, listing)| (word, &listing.numbers))
        .collect();
    run.pass("protected_tests", json!(numbers));
    Ok(listings)
}

/// The blocker about packages that the tests load and that the copy of `vendor/` does not have,
/// if there are any. Their absence says nothing about the candidate, so the verdict is `NOT_RUN`
/// and not `FAIL` (MME-9774). A package of a `path` repository is a link, and the copy leaves links
/// out.
fn needed_blocker(packages: &[LeftOut]) -> Option<String> {
    let (linked, absent): (Vec<&LeftOut>, Vec<&LeftOut>) = packages
        .iter()
        .filter(|package| package.needed())
        .partition(|package| package.linked);
    let mut said = Vec::new();
    if !linked.is_empty() {
        said.push(format!(
            "linked_package_missing: {}",
            left_out_message(&linked)
        ));
    }
    if !absent.is_empty() {
        said.push(format!("vendor_unavailable: {}", left_out_message(&absent)));
    }
    (!said.is_empty()).then(|| said.join("; "))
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

/// List the protected tests in the frozen base, once for each program that the task uses.
fn list(
    request: &Request<'_>,
    vendor: &Path,
    runs: &[(&str, Php, &VerificationCommand)],
    files: &[String],
    scrub: &Scrubber,
    contain: &Containment,
) -> Result<Listings, Refusal> {
    let mut listings = Listings::new();
    let base = Checkout::new(request, "base")
        .map_err(|error| ("protected_tests", format!("workspace_unavailable: {error}")))?;
    bring_vendor(vendor, base.path())?;
    for &(word, php, command) in runs {
        if listings.contains_key(word) {
            continue;
        }
        let listing = list_cases(
            base.path(),
            request.scratch,
            command,
            php,
            files,
            scrub,
            contain,
        )
        .map_err(|error| ("protected_tests", error))?;
        listings.insert(word.to_owned(), listing);
    }
    Ok(listings)
}

/// Copy the repository's `vendor/` into a checkout, reporting which files were left out.
fn bring_vendor(vendor: &Path, checkout: &Path) -> Result<Vec<PathBuf>, Refusal> {
    copy_vendor(vendor, &checkout.join("vendor")).map_err(|error| {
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
    // The report is read only as the one regular file at the path the verifier chose: a link
    // or a second name for another file is not the program's report.
    if let Ok(meta) = std::fs::symlink_metadata(file) {
        use std::os::unix::fs::MetadataExt as _;
        if !meta.is_file() || meta.nlink() != 1 {
            return Err(format!(
                "the JUnit report {} is not one regular file",
                file.display()
            ));
        }
    }
    let bytes = std::fs::read(file).unwrap_or_default();
    let mut cases = reported(&bytes)?;
    for case in &mut cases {
        case.name = scrub.clean(case.name.as_bytes());
    }
    Ok(cases)
}

#[cfg(test)]
mod tests;
