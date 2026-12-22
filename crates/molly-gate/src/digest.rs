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

/// Files outside the test that decide how it runs: Pest's bootstrap, PHPUnit's configuration
/// under each name PHPUnit reads, Composer's autoload (`autoload-dev` can load any file before a
/// test), the base test case, and Cargo's manifest, lock, settings and build script. A lock
/// records each, `null` for one that is not there, so a run cannot change how the locked test
/// behaves without touching the test itself: a file that appears, changes or goes away after
/// the lock is refused, and one absent at both times is fine.
pub const TEST_BOOTSTRAP: &[&str] = &[
    "tests/Pest.php",
    "tests/TestCase.php",
    "phpunit.xml",
    "phpunit.xml.dist",
    "phpunit.dist.xml",
    "composer.json",
    "composer.lock",
    "Cargo.toml",
    "Cargo.lock",
    ".cargo/config.toml",
    "build.rs",
];

/// The sha256 of each [`TEST_BOOTSTRAP`] file, `null` for a file that does not exist.
pub fn bootstrap_hashes(repo: &Path) -> Result<serde_json::Value, FileError> {
    let mut hashes = serde_json::Map::new();
    for path in TEST_BOOTSTRAP {
        let hash = file_sha256(repo, path)?;
        hashes.insert((*path).to_owned(), serde_json::json!(hash));
    }
    Ok(serde_json::Value::Object(hashes))
}

#[cfg(test)]
mod tests {
    use super::*;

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
