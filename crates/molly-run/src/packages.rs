//! The packages that Composer installed for a PHP project, for a run that works on a commit. The
//! commit names them in `composer.lock`, and the folder of the repository has them in `vendor/`.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

use crate::RunError;
use crate::Task;
use crate::workspace::{left_out_line, recorded_paths};
use molly_verify::{copy_vendor, needs_vendor};

/// The packages named by a `composer.lock` or an `installed.json`.
#[derive(Deserialize)]
struct List {
    packages: Vec<Package>,
    #[serde(default, rename = "packages-dev")]
    dev: Vec<Package>,
}

/// One package that Composer knows.
#[derive(Deserialize)]
struct Package {
    name: String,
    version: String,
    dist: Option<Origin>,
    source: Option<Origin>,
}

/// Where Composer got a package, an archive or a source checkout.
#[derive(Deserialize)]
struct Origin {
    reference: Option<String>,
}

/// The version and the reference of each package, by its name.
pub(crate) type Packages = BTreeMap<String, (String, Option<String>)>;

/// The packages in the text of a `composer.lock` or of a `vendor/composer/installed.json`.
///
/// # Errors
///
/// Returns the place where the text stops being such a list. The words of the JSON reader could
/// quote a value of the file, so they are left out.
pub(crate) fn listed(text: &[u8]) -> Result<Packages, String> {
    let list: List = serde_json::from_slice(text)
        .map_err(|error| format!("line {}, column {}", error.line(), error.column()))?;
    let mut packages = Packages::new();
    for package in list.packages.into_iter().chain(list.dev) {
        let reference = package
            .dist
            .as_ref()
            .and_then(|origin| origin.reference.clone())
            .or_else(|| {
                package
                    .source
                    .as_ref()
                    .and_then(|origin| origin.reference.clone())
            });
        packages.insert(package.name, (package.version, reference));
    }
    Ok(packages)
}

/// What the two lists do not have in common, at most ten packages by name. `None` when they are
/// the same.
pub(crate) fn difference(wanted: &Packages, there: &Packages) -> Option<String> {
    let mut names = BTreeSet::new();
    for name in wanted.keys().chain(there.keys()) {
        names.insert(name.as_str());
    }
    let mut said = Vec::new();
    let mut more = 0;
    for name in names {
        match about(name, wanted.get(name), there.get(name)) {
            Some(text) if said.len() < 10 => said.push(text),
            Some(_) => more += 1,
            None => {}
        }
    }
    if said.is_empty() {
        return None;
    }
    let mut words = said.join(", ");
    if more > 0 {
        words = format!("{words}, and {more} more");
    }
    Some(words)
}

/// The sentence about the package `name`, from what each list has for it. `None` when both have
/// the same version and reference.
fn about(
    name: &str,
    wanted: Option<&(String, Option<String>)>,
    there: Option<&(String, Option<String>)>,
) -> Option<String> {
    match (wanted, there) {
        (Some((wanted_version, wanted_reference)), Some((there_version, there_reference))) => {
            if wanted_version == there_version && wanted_reference == there_reference {
                None
            } else if wanted_version != there_version {
                Some(format!(
                    "{name} is {there_version} and not {wanted_version}"
                ))
            } else {
                let there_reference = match there_reference {
                    Some(reference) => reference.as_str(),
                    None => "an unknown reference",
                };
                let wanted_reference = match wanted_reference {
                    Some(reference) => reference.as_str(),
                    None => "an unknown reference",
                };
                Some(format!(
                    "{name} {wanted_version} is at {there_reference} and not at {wanted_reference}"
                ))
            }
        }
        (Some((version, _reference)), None) => Some(format!("{name} {version} is missing")),
        (None, Some((version, _reference))) => Some(format!("{name} {version} is too much")),
        (None, None) => None,
    }
}

/// Where Composer writes which packages it installed.
const INSTALLED: &str = "vendor/composer/installed.json";

/// What to do when the commit does not say which packages it needs.
const A_COPY: &str =
    "Leave out revision, and give the task a copy of the repository with its vendor/.";
/// What to do when the folder does not have the packages of the commit.
const INSTALL: &str = "Check out this commit, here or in a worktree, run composer install there, and name that directory in repo.";

/// The program that needs the packages from the folder of the repository, if one does: the task
/// names a commit, a command runs a program of Composer, and the commit does not have the packages
/// itself. The copy of `vendor/` and the evidence both ask this.
pub(crate) fn from_folder<'a>(task: &'a Task, base: &[String]) -> Option<&'a str> {
    task.revision.as_ref()?;
    if base.iter().any(|path| path == INSTALLED) {
        return None;
    }
    for command in &task.verification {
        if needs_vendor(&command.cmd) {
            return command.cmd.first().map(|program| program.as_str());
        }
    }
    None
}

/// The packages that `composer.lock` of the commit names.
fn locked(trusted: &Path) -> Result<Packages, String> {
    let path = trusted.join("composer.lock");
    let text = match std::fs::read(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(
                "this commit has no composer.lock, so it does not say which packages it needs."
                    .to_owned(),
            );
        }
        Err(error) => {
            return Err(format!(
                "composer.lock of this commit cannot be read: {error}."
            ));
        }
    };
    listed(&text).map_err(|place| {
        format!(
            "composer.lock of this commit has no list of packages that a run can read ({place})."
        )
    })
}

/// The packages that `vendor/composer/installed.json` of the folder has.
fn installed(repo: &Path) -> Result<Packages, String> {
    let vendor = repo.join("vendor");
    if vendor.is_symlink() {
        return Err("vendor/ is a link. A run does not follow it, because it can lead to the packages of another commit. Remove the link.".to_owned());
    }
    let path = repo.join(INSTALLED);
    let text = match std::fs::read(&path) {
        Ok(text) => text,
        Err(error) => {
            return Err(format!(
                "vendor/composer/installed.json cannot be read: {error}."
            ));
        }
    };
    listed(&text).map_err(|place| {
        format!(
            "vendor/composer/installed.json has no list of packages that a run can read ({place})."
        )
    })
}

/// Whether the packages of the folder are the ones that the commit names.
fn compare(repo: &Path, trusted: &Path) -> Result<(), String> {
    let wanted = locked(trusted).map_err(|error| format!("{error} {A_COPY}"))?;
    let there = installed(repo).map_err(|error| format!("{error} {INSTALL}"))?;
    if let Some(differs) = difference(&wanted, &there) {
        return Err(format!(
            "vendor/ does not have the packages that composer.lock of this commit names: {differs}. {INSTALL}"
        ));
    }
    Ok(())
}

/// Copy the packages of the repository `repo` into the checkout `trusted` of a commit, when they
/// are the ones that `composer.lock` of the commit names. Says on stderr which files stay out, and
/// gives their paths relative to `repo`. Writes nothing into `repo`. `program` is the one that
/// needs the packages.
///
/// # Errors
///
/// Returns [`RunError::Io`] with what differs and what to do, and when the disk fails.
pub(crate) fn bring(repo: &Path, trusted: &Path, program: &str) -> Result<Vec<String>, RunError> {
    let message = |text: String| {
        RunError::Io(format!(
            "repo {}: verification runs {program}, and {text}",
            repo.display()
        ))
    };
    compare(repo, trusted).map_err(&message)?;
    let left_out = copy_vendor(&repo.join("vendor"), &trusted.join("vendor"))
        .map_err(|error| message(format!("vendor/ cannot be copied: {error}.")))?;
    let mut reported = Vec::new();
    for path in left_out {
        if path.ends_with(".git") {
            continue;
        }
        reported.push(Path::new("vendor").join(path));
    }
    let names = recorded_paths(&reported);
    if let Some(line) = left_out_line(reported) {
        eprintln!("{line}");
    }
    Ok(names)
}

#[cfg(test)]
mod tests;
