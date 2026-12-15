//! The packages that Composer installed for a PHP project, for a run that works on a commit. The
//! commit names them in `composer.lock`, and the folder of the repository has them in `vendor/`.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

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

#[cfg(test)]
mod tests;
