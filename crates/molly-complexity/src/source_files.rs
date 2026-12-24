//! Port of `src/Complexity/Support/SourceFiles.php`.
//!
//! Recursive file enumeration with the standard library. Paths are byte strings, as in PHP, so a
//! file name that is not UTF-8 survives until it reaches a report, where PHP's `json_encode`
//! rejects it. Results are sorted by root-relative path, and relative paths always use forward
//! slashes, so report keys match across operating systems.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::clever_config::CleverConfig;
use crate::php_text;

const ALWAYS_EXCLUDE: [&str; 4] = ["vendor", "node_modules", "storage", ".git"];

/// The files found under the configured paths, and the configured paths that do not exist.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoundFiles {
    /// Absolute paths, sorted by their root-relative path.
    pub files: Vec<Vec<u8>>,
    pub missing: Vec<String>,
}

pub struct SourceFiles<'a> {
    config: &'a CleverConfig,
}

#[cfg(unix)]
fn os_bytes(value: &OsStr) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    value.as_bytes().to_vec()
}

#[cfg(not(unix))]
fn os_bytes(value: &OsStr) -> Vec<u8> {
    value.to_string_lossy().into_owned().into_bytes()
}

#[cfg(unix)]
fn path_of(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    PathBuf::from(OsStr::from_bytes(bytes))
}

#[cfg(not(unix))]
fn path_of(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

/// PHP's reason text for a failed directory open, such as "Permission denied".
fn reason(error: &std::io::Error) -> String {
    let text = error.to_string();
    match text.split_once(" (os error") {
        Some((reason, _)) => reason.to_owned(),
        None => text,
    }
}

impl<'a> SourceFiles<'a> {
    #[must_use]
    pub fn new(config: &'a CleverConfig) -> Self {
        SourceFiles { config }
    }

    /// The files under each relative path whose extension is in `extensions`.
    ///
    /// # Errors
    ///
    /// The message PHP's `RecursiveDirectoryIterator` throws when a directory cannot be opened.
    pub fn files(
        &self,
        relative_paths: &[String],
        extensions: &[String],
    ) -> Result<FoundFiles, String> {
        let root = self.root();
        let exclude: Vec<&str> = ALWAYS_EXCLUDE
            .iter()
            .copied()
            .chain(self.config.exclude_dirs.iter().map(String::as_str))
            .collect();

        let mut files: Vec<Vec<u8>> = Vec::new();
        let mut missing = Vec::new();

        for relative in relative_paths {
            let absolute = format!("{root}/{relative}");
            let path = Path::new(&absolute);

            if path.is_file() {
                if Self::matches(absolute.as_bytes(), extensions) {
                    files.push(absolute.into_bytes());
                }
                continue;
            }

            if !path.is_dir() {
                missing.push(relative.clone());
                continue;
            }

            let mut found = Vec::new();
            Self::walk(absolute.as_bytes(), &exclude, &mut found)?;
            files.extend(
                found
                    .into_iter()
                    .filter(|file| Self::matches(file, extensions)),
            );
        }

        // Overlapping configured paths can enumerate one file twice; cloc de-duplicates, so
        // this does too (`array_unique` keeps the first of each).
        let mut seen: HashSet<Vec<u8>> = HashSet::new();
        files.retain(|file| seen.insert(file.clone()));

        // `usort` is stable in PHP 8, and so is `sort_by`.
        files.sort_by_cached_key(|file| self.relative(file));

        Ok(FoundFiles { files, missing })
    }

    /// Root-relative path with forward slashes, the report-stable form.
    #[must_use]
    pub fn relative(&self, absolute: &[u8]) -> Vec<u8> {
        let root = self.root().as_bytes();

        let stripped = absolute
            .strip_prefix(root)
            .and_then(|rest| rest.strip_prefix(b"/"))
            .unwrap_or(absolute);

        stripped
            .iter()
            .map(|byte| if *byte == b'\\' { b'/' } else { *byte })
            .collect()
    }

    /// Lowercased extension, with `.blade.php` reported as `blade.php` so the line classifier can
    /// pick the Blade comment profile.
    #[must_use]
    pub fn extension_of(path: &[u8]) -> Vec<u8> {
        let unified: Vec<u8> = path
            .iter()
            .map(|byte| if *byte == b'\\' { b'/' } else { *byte })
            .collect();
        let name = php_text::basename(&unified).to_ascii_lowercase();

        if name.ends_with(b".blade.php") {
            return b"blade.php".to_vec();
        }

        match name.iter().rposition(|byte| *byte == b'.') {
            Some(position) => name.get(position + 1..).unwrap_or_default().to_vec(),
            None => Vec::new(),
        }
    }

    /// File contents, or `None` when unreadable or binary (a NUL byte in the first KiB).
    /// Callers count the `None`s into their probe warnings.
    #[must_use]
    pub fn read(absolute: &[u8]) -> Option<Vec<u8>> {
        let path = path_of(absolute);
        if !path.is_file() {
            return None;
        }

        let contents = std::fs::read(&path).ok()?;
        let head = contents.get(..1024).unwrap_or(&contents);

        if head.contains(&0) {
            None
        } else {
            Some(contents)
        }
    }

    fn root(&self) -> &str {
        php_text::rtrim_slashes(&self.config.root)
    }

    /// Every regular file under `directory`, skipping symbolic links, excluded directory names
    /// and any directory whose name starts with a dot.
    fn walk(directory: &[u8], exclude: &[&str], found: &mut Vec<Vec<u8>>) -> Result<(), String> {
        let entries = std::fs::read_dir(path_of(directory)).map_err(|error| {
            format!(
                "RecursiveDirectoryIterator::__construct({}): Failed to open directory: {}",
                String::from_utf8_lossy(directory),
                reason(&error)
            )
        })?;

        for entry in entries.flatten() {
            let name = os_bytes(&entry.file_name());
            let mut child = directory.to_vec();
            if !child.ends_with(b"/") {
                child.push(b'/');
            }
            child.extend_from_slice(&name);

            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                let excluded = exclude
                    .iter()
                    .any(|item| item.as_bytes() == name.as_slice());
                if !excluded && !name.starts_with(b".") {
                    Self::walk(&child, exclude, found)?;
                }
            } else if kind.is_file() {
                found.push(child);
            }
        }

        Ok(())
    }

    fn matches(path: &[u8], extensions: &[String]) -> bool {
        let extension = Self::extension_of(path);
        let listed = |name: &[u8]| extensions.iter().any(|item| item.as_bytes() == name);

        if extension == b"blade.php" {
            return listed(b"blade.php") || listed(b"php");
        }

        listed(&extension)
    }
}
