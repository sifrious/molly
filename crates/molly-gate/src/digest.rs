//! What an approval or a lock names: the exact bytes of files.
//!
//! [`files_digest`] is `src/Actions/DigestTaskFiles.php` `of`: the SHA-256 of one line per path,
//! `path NUL hash LF`, sorted by path as PHP's `ksort(SORT_STRING)` sorts, with `missing` for a
//! file that does not exist. [`file_sha256`] reads one file of a repository and refuses a path
//! that leaves it, leads through a symbolic link, or names something that is not a regular file.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Lower-case hex SHA-256 of `bytes`, the form PHP's `hash('sha256', ...)` writes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut text = String::with_capacity(64);
    for byte in digest {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

/// `DigestTaskFiles::of`: one digest for a set of files, `None` for a file that is missing.
///
/// A `BTreeMap<String, _>` iterates in byte order, which is the order `ksort($hashes,
/// SORT_STRING)` gives. A path made only of digits becomes an integer key in PHP, but
/// `SORT_STRING` compares it as text and the concatenation prints the same digits, so the bytes
/// agree; the corpus in `resources/parity/gate` has such a case.
pub fn files_digest(hashes: &BTreeMap<String, Option<String>>) -> String {
    let mut text = String::new();
    for (path, hash) in hashes {
        text.push_str(path);
        text.push('\0');
        text.push_str(hash.as_deref().unwrap_or("missing"));
        text.push('\n');
    }
    sha256_hex(text.as_bytes())
}

/// Why a file of the repository could not be digested.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileError {
    /// The path is not a repository path: absolute, empty, or with an empty, `.` or `..` part.
    Path(String),
    /// A part of the path, or the file itself, is a symbolic link.
    Symlink(String),
    /// The path names a directory or another file that is not a regular file.
    NotRegular(String),
    /// Reading failed.
    Unreadable(String, String),
}

impl std::fmt::Display for FileError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileError::Path(path) => write!(
                formatter,
                "PATH_INVALID: {path} is not a path inside the repository."
            ),
            FileError::Symlink(path) => write!(
                formatter,
                "PATH_SYMLINK: {path} leads through a symbolic link. Molly digests regular files only."
            ),
            FileError::NotRegular(path) => {
                write!(formatter, "PATH_NOT_FILE: {path} is not a regular file.")
            }
            FileError::Unreadable(path, reason) => write!(
                formatter,
                "FILE_UNREADABLE: Molly could not read {path} ({reason}). Make it readable by this user."
            ),
        }
    }
}

/// Refuse a path that is not a plain repository path (`common.schema.json#/$defs/repo_path`).
pub fn check_repo_path(path: &str) -> Result<(), FileError> {
    if path.is_empty()
        || path.len() > 1000
        || path.starts_with('/')
        || path.contains('\0')
        || path.contains('\\')
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(FileError::Path(path.to_owned()));
    }
    Ok(())
}

/// The file at `path` below `repo`, refusing every symbolic link on the way.
///
/// Returns `Ok(None)` when the file does not exist. The repository directory itself may be
/// reached through a link (macOS `/tmp` is one); nothing below it may.
pub fn resolve(repo: &Path, path: &str) -> Result<Option<PathBuf>, FileError> {
    check_repo_path(path)?;
    let mut current = repo.to_path_buf();
    let parts: Vec<&str> = path.split('/').collect();
    for (index, part) in parts.iter().enumerate() {
        current.push(part);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(FileError::Symlink(path.to_owned()));
            }
            Ok(meta) if index + 1 == parts.len() => {
                if !meta.file_type().is_file() {
                    return Err(FileError::NotRegular(path.to_owned()));
                }
            }
            Ok(meta) => {
                if !meta.file_type().is_dir() {
                    return Err(FileError::NotRegular(path.to_owned()));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(FileError::Unreadable(path.to_owned(), error.to_string()));
            }
        }
    }
    Ok(Some(current))
}

/// The SHA-256 of one repository file, `None` when it does not exist.
pub fn file_sha256(repo: &Path, path: &str) -> Result<Option<String>, FileError> {
    let Some(file) = resolve(repo, path)? else {
        return Ok(None);
    };
    let bytes = std::fs::read(&file)
        .map_err(|error| FileError::Unreadable(path.to_owned(), error.to_string()))?;
    // The file may have been swapped for a link between the check and the read.
    if std::fs::symlink_metadata(&file)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(true)
    {
        return Err(FileError::Symlink(path.to_owned()));
    }
    Ok(Some(sha256_hex(&bytes)))
}

/// `DigestTaskFiles::handle`: the test and every other path, each hashed as it is now.
pub fn task_files(
    repo: &Path,
    test_path: &str,
    paths: &[String],
) -> Result<(BTreeMap<String, Option<String>>, String), FileError> {
    let mut hashes = BTreeMap::new();
    for path in std::iter::once(test_path).chain(paths.iter().map(String::as_str)) {
        hashes.insert(path.to_owned(), file_sha256(repo, path)?);
    }
    let digest = files_digest(&hashes);
    Ok((hashes, digest))
}

/// The version of the bootstrap rule a lock records as `bootstrap_version`. A lock without it
/// recorded an older, shorter list and must be made again.
pub const BOOTSTRAP_VERSION: u64 = 2;

/// Folders the bootstrap does not walk into: git's own data, and what tools install or build
/// (`vendor` follows `composer.lock`, `target` and `node_modules` are build output).
const NOT_WALKED: &[&str] = &[".git", "vendor", "node_modules", "target"];

/// A file outside the test that decides how it runs: exactly the files the verifier refuses a
/// candidate to change ([`molly_verify::is_build_control`]), at any depth, outside
/// [`NOT_WALKED`]. That covers Pest's bootstrap, PHPUnit's configuration under each name,
/// Composer's manifest and lock, Cargo's manifests, locks, settings, toolchain files and build
/// scripts, in the root and in every member or package folder.
#[must_use]
pub fn is_bootstrap(path: &str) -> bool {
    !path.split('/').any(|part| NOT_WALKED.contains(&part))
        && (molly_verify::is_build_control(path)
            || path == "tests/TestCase.php"
            || path.ends_with("/tests/TestCase.php"))
}

/// The sha256 of every [`is_bootstrap`] file of the work tree, by path. A lock records this
/// map, and a run is refused when a file of it appears, changes or goes away.
pub fn bootstrap_hashes(repo: &Path) -> Result<serde_json::Value, FileError> {
    let top = std::fs::canonicalize(repo)
        .map_err(|error| FileError::Unreadable(repo.display().to_string(), error.to_string()))?;
    let mut found = Vec::new();
    let mut folders = vec![String::new()];
    while let Some(folder) = folders.pop() {
        let dir = if folder.is_empty() {
            top.clone()
        } else {
            top.join(&folder)
        };
        let listing = std::fs::read_dir(&dir)
            .map_err(|error| FileError::Unreadable(folder.clone(), error.to_string()))?;
        for entry in listing {
            let entry =
                entry.map_err(|error| FileError::Unreadable(folder.clone(), error.to_string()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = if folder.is_empty() {
                name.clone()
            } else {
                format!("{folder}/{name}")
            };
            let kind = entry
                .file_type()
                .map_err(|error| FileError::Unreadable(path.clone(), error.to_string()))?;
            if kind.is_dir() {
                if !NOT_WALKED.contains(&name.as_str()) {
                    folders.push(path);
                }
            } else if is_bootstrap(&path) {
                found.push(path);
            }
        }
    }
    let mut hashes = serde_json::Map::new();
    found.sort();
    for path in found {
        let hash = file_sha256(repo, &path)?;
        hashes.insert(path, serde_json::json!(hash));
    }
    Ok(serde_json::Value::Object(hashes))
}

/// The paths whose hash differs between two bootstrap maps, a path in one and not the other
/// included.
#[must_use]
pub fn bootstrap_changes(locked: &serde_json::Value, now: &serde_json::Value) -> Vec<String> {
    let empty = serde_json::Map::new();
    let locked = locked.as_object().unwrap_or(&empty);
    let now = now.as_object().unwrap_or(&empty);
    let mut paths: Vec<&String> = locked.keys().chain(now.keys()).collect();
    paths.sort();
    paths.dedup();
    paths
        .into_iter()
        .filter(|path| locked.get(*path) != now.get(*path))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reviewer's list: every file the verifier protects is part of the bootstrap, at any
    /// depth; what tools install or build is not walked.
    #[test]
    fn the_bootstrap_is_what_the_verifier_protects() {
        for path in [
            "rust-toolchain",
            "rust-toolchain.toml",
            ".cargo/config",
            ".cargo/config.toml",
            "crates/a/Cargo.toml",
            "crates/a/build.rs",
            "packages/p/phpunit.xml",
            "packages/p/tests/Pest.php",
            "tests/TestCase.php",
            "composer.lock",
        ] {
            assert!(is_bootstrap(path), "{path}");
            assert!(
                molly_verify::is_build_control(path) || path.ends_with("TestCase.php"),
                "{path}"
            );
        }
        for path in [
            "src/lib.rs",
            "vendor/a/b/composer.json",
            "target/debug/build.rs",
        ] {
            assert!(!is_bootstrap(path), "{path}");
        }
    }

    #[test]
    fn empty_input_hashes_the_empty_string() {
        assert_eq!(
            files_digest(&BTreeMap::new()),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn refuses_paths_that_leave_the_repository() {
        for path in ["", "/etc/passwd", "a/../b", "./a", "a//b", "a\\b"] {
            assert!(check_repo_path(path).is_err(), "{path}");
        }
        assert!(check_repo_path("tests/Feature/A.php").is_ok());
    }
}
