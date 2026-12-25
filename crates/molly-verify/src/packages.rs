//! The copy of `vendor/`, where Composer installs the packages of a PHP project, and the packages
//! that such a copy leaves out.

use std::ffi::OsStr;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;

/// Whether a file holds the secrets of one machine. The name decides it, nothing is read.
#[must_use]
pub fn is_dotenv(name: &OsStr) -> bool {
    name == ".env"
}

/// Copy the directory `from` to `to`, without links, `.env` files and `.git` entries. Gives
/// the paths inside of `from` that were left out.
///
/// # Errors
///
/// Returns the error of the disk, also when `from` is not there or is no directory.
pub fn copy_vendor(from: &Path, to: &Path) -> io::Result<Vec<PathBuf>> {
    let metadata = std::fs::symlink_metadata(from)?;
    if !metadata.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "it is not a directory",
        ));
    }
    std::fs::create_dir_all(to)?;
    let mut left_out: Vec<PathBuf> = Vec::new();
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        let kind = entry.file_type()?;
        let is_git = name.eq_ignore_ascii_case(".git");
        if is_git || (is_dotenv(&name) && kind.is_file()) || (!kind.is_dir() && !kind.is_file()) {
            left_out.push(PathBuf::from(&name));
        } else if kind.is_dir() {
            left_out.extend(
                copy_vendor(&entry.path(), &to.join(&name))?
                    .into_iter()
                    .map(|path| Path::new(&name).join(path)),
            );
        } else {
            std::fs::copy(entry.path(), to.join(&name))?;
        }
    }
    left_out.sort();
    Ok(left_out)
}

/// Where Composer writes which packages it installed, inside `vendor/`.
const INSTALLED: &str = "composer/installed.json";

/// Where Composer lists the files that its autoloader includes on every start, inside `vendor/`.
const AUTOLOAD_FILES: &str = "composer/autoload_files.php";

/// The autoloader of Composer maps the classes of the package or includes its files.
pub const LOADED_BY_AUTOLOAD: &str = "autoload";
/// Laravel registers a service provider of the package on every start of the application.
pub const LOADED_BY_PROVIDER: &str = "Laravel provider";
/// A line of `vendor/composer/autoload_files.php` includes a file of the package on every start.
pub const LOADED_BY_FILES: &str = "autoload_files.php";

/// A package that `vendor/composer/installed.json` names and that a copy of `vendor/` does not
/// have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOut {
    /// The name of the package, such as `acme/linked`.
    pub name: String,
    /// Its directory inside `vendor/`, such as `acme/linked`.
    pub directory: String,
    /// Whether that directory, or a directory above it inside `vendor/`, is a link in the
    /// `vendor/` that the copy was made from. Composer makes such a link for a package of a `path`
    /// repository, and [`copy_vendor`] leaves every link out.
    pub linked: bool,
    /// What loads the package when the tests start: [`LOADED_BY_AUTOLOAD`],
    /// [`LOADED_BY_PROVIDER`] and [`LOADED_BY_FILES`]. Empty when nothing does.
    pub loaded_by: Vec<&'static str>,
}

impl LeftOut {
    /// Whether the tests would start without a package that they load.
    #[must_use]
    pub fn needed(&self) -> bool {
        !self.loaded_by.is_empty()
    }
}

/// The packages that `composer/installed.json` of the copy `copy` names and whose directories
/// `copy` does not have. `from` is the `vendor/` that `copy` was made from, with its links.
///
/// The rule reads three places to decide whether the tests need such a package. It does not ask
/// whether a test calls the package, so it can name a package that the tests never use:
///
/// * The entry of the package in `installed.json` has an `autoload` section with at least one
///   entry. The autoloader of Composer maps its classes or includes its files.
/// * The same entry names a class in `extra.laravel.providers`. Laravel registers that provider
///   whenever the application starts, and a test of Laravel starts the application.
/// * A line of `composer/autoload_files.php` includes a file in the directory of the package, or
///   in the directory that its link leads to. Composer includes these files on every start.
///
/// A package without any of these, such as one that has assets only, is not needed. A
/// metapackage has no directory, so it is never left out. A list that cannot be read gives no
/// package: whoever reads `installed.json` for the versions says what is wrong with it.
#[must_use]
pub fn left_out_packages(from: &Path, copy: &Path) -> Vec<LeftOut> {
    let Ok(text) = std::fs::read(copy.join(INSTALLED)) else {
        return Vec::new();
    };
    let Ok(list) = serde_json::from_slice::<Value>(&text) else {
        return Vec::new();
    };
    let Some(packages) = list["packages"].as_array() else {
        return Vec::new();
    };
    let files = autoloaded_files(from, copy);
    let mut left_out = Vec::new();
    for package in packages {
        let Some(name) = package["name"].as_str() else {
            continue;
        };
        let Some(directory) = install_directory(package, name) else {
            continue;
        };
        let there =
            std::fs::symlink_metadata(copy.join(&directory)).is_ok_and(|meta| meta.is_dir());
        if there {
            continue;
        }
        let link = link_on_the_way(from, &directory);
        let mut loaded_by = Vec::new();
        if has_entries(&package["autoload"]) {
            loaded_by.push(LOADED_BY_AUTOLOAD);
        }
        if has_entries(&package["extra"]["laravel"]["providers"]) {
            loaded_by.push(LOADED_BY_PROVIDER);
        }
        if files
            .iter()
            .any(|file| file.is_in(&directory, link.as_deref()))
        {
            loaded_by.push(LOADED_BY_FILES);
        }
        left_out.push(LeftOut {
            name: name.to_owned(),
            directory,
            linked: link.is_some(),
            loaded_by,
        });
    }
    left_out
}

/// What a run says about packages that a copy of `vendor/` leaves out, all linked or none.
/// Needed packages stop a run, and the text says what to run. The others only get a warning.
#[must_use]
pub fn left_out_message(packages: &[&LeftOut]) -> String {
    let named = packages
        .iter()
        .map(|package| {
            let why = if package.needed() {
                package.loaded_by.join(", ")
            } else {
                "nothing loads it".to_owned()
            };
            format!("{} (vendor/{}: {why})", package.name, package.directory)
        })
        .collect::<Vec<_>>()
        .join(", ");
    let linked = packages.iter().all(|package| package.linked);
    let needed = packages.iter().any(|package| package.needed());
    match (linked, needed) {
        (true, true) => format!(
            "{named}. Each of these packages is a link in vendor/ to a Composer path repository, and the tests load it when they start. A copy of vendor/ leaves links out, so the tests would start without it. Install with COMPOSER_MIRROR_PATH_REPOS=1 composer install, so that Composer copies each package into vendor/."
        ),
        (true, false) => format!(
            "{named}. Each of these packages is a link in vendor/ to a Composer path repository, and a copy of vendor/ leaves it out. Nothing loads it when the tests start: it has no autoload, no Laravel provider and no line in vendor/composer/autoload_files.php. A check that needs it fails."
        ),
        (false, _) => format!(
            "{named}. vendor/composer/installed.json names each of these packages, and vendor/ has no directory for it. Run composer install."
        ),
    }
}

/// The directory of a package inside `vendor/`: `install-path` of its entry, which is relative to
/// `vendor/composer/`, or its name for a list without it. `None` for a metapackage, whose
/// `install-path` is null, and for a path that leaves `vendor/`.
fn install_directory(package: &Value, name: &str) -> Option<String> {
    match package.get("install-path") {
        None => inside_vendor(Path::new(name)),
        Some(Value::String(path)) => inside_vendor(&Path::new("composer").join(path)),
        Some(_) => None,
    }
}

/// A relative path inside `vendor/` without `.` and `..`, such as `acme/linked`. `None` when it
/// leaves `vendor/` or is `vendor/` itself.
fn inside_vendor(path: &Path) -> Option<String> {
    let mut parts: Vec<&OsStr> = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() {
        return None;
    }
    let parts: Vec<String> = parts
        .iter()
        .map(|part| part.to_string_lossy().into_owned())
        .collect();
    Some(parts.join("/"))
}

/// The first link on the way from `from` to `directory`, the directory itself included.
fn link_on_the_way(from: &Path, directory: &str) -> Option<PathBuf> {
    let mut path = from.to_path_buf();
    for part in directory.split('/') {
        path.push(part);
        if std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Some(path);
        }
    }
    None
}

/// Whether a value of `installed.json` lists something: an `autoload` section with an entry
/// that is not empty, or a list of providers with a class in it.
fn has_entries(value: &Value) -> bool {
    match value {
        Value::Object(members) => members.values().any(has_entries),
        Value::Array(items) => !items.is_empty(),
        Value::String(text) => !text.is_empty(),
        _ => false,
    }
}

/// A file that `autoload_files.php` includes on every start.
enum Included {
    /// A path inside `vendor/`, written as `$vendorDir . '/acme/linked/helpers.php'`.
    InVendor(String),
    /// Any other path: `$baseDir . '/…'` below the repository, or an absolute one.
    Elsewhere(PathBuf),
}

impl Included {
    /// Whether this file is in the package `directory`, or below the place that its `link`
    /// leads to.
    fn is_in(&self, directory: &str, link: Option<&Path>) -> bool {
        match self {
            Included::InVendor(path) => {
                path == directory || path.starts_with(&format!("{directory}/"))
            }
            Included::Elsewhere(path) => {
                let Some(target) = link.and_then(|link| link.canonicalize().ok()) else {
                    return false;
                };
                let real = path.canonicalize().unwrap_or_else(|_| path.clone());
                real.starts_with(target)
            }
        }
    }
}

/// The files of `composer/autoload_files.php`, read from `copy` and else from `from`. Composer
/// writes one line for each file: `'<hash>' => $vendorDir . '/acme/linked/helpers.php',`.
fn autoloaded_files(from: &Path, copy: &Path) -> Vec<Included> {
    let text = std::fs::read_to_string(copy.join(AUTOLOAD_FILES))
        .or_else(|_| std::fs::read_to_string(from.join(AUTOLOAD_FILES)))
        .unwrap_or_default();
    let base = from.parent().unwrap_or(from);
    text.lines()
        .filter_map(|line| {
            let (_, path) = line.split_once("=>")?;
            let path = path.trim().trim_end_matches(',').trim();
            let quoted = |rest: &str| {
                let rest = rest.trim_start().strip_prefix('\'')?;
                rest.strip_suffix('\'').map(str::to_owned)
            };
            if let Some(rest) = path.strip_prefix("$vendorDir .") {
                let inside = quoted(rest)?;
                return Some(Included::InVendor(
                    inside.trim_start_matches('/').to_owned(),
                ));
            }
            if let Some(rest) = path.strip_prefix("$baseDir .") {
                let inside = quoted(rest)?;
                return Some(Included::Elsewhere(
                    base.join(inside.trim_start_matches('/')),
                ));
            }
            quoted(path).map(|absolute| Included::Elsewhere(PathBuf::from(absolute)))
        })
        .collect()
}

#[cfg(test)]
mod tests;
