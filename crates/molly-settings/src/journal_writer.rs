//! Port of `src/Journal/JournalWriter.php`: validate and atomically replace private journal files
//! and Molly support files.

use std::fs::{self, DirBuilder};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
use std::path::Path;

use sha2::{Digest as _, Sha256};

use crate::{CodedError, directory};

/// What `replaceFile` expects the destination to hold, as PHP's `$expectedHash` argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expected {
    /// `null`: skip the compare-and-swap check.
    Skip,
    /// `false`: the file must not exist.
    Absent,
    /// A SHA-256 the existing file must match.
    Hash(String),
}

/// The hex SHA-256 of some bytes, as `hash('sha256', $bytes)`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn invalid_directory() -> CodedError {
    CodedError::new(
        "JOURNAL_PATH_INVALID: Journal directories must remain inside the workspace without links.",
    )
}

fn changed_during_export() -> CodedError {
    CodedError::new("JOURNAL_WRITE_FAILED: The existing file changed during export.")
}

/// Validates and replaces journal files.
#[derive(Debug, Clone, Copy, Default)]
pub struct JournalWriter;

impl JournalWriter {
    /// `ensureDirectory($path)`: a real directory, created with mode 0700 when missing and
    /// closed to group and other accounts when it already exists.
    ///
    /// # Errors
    ///
    /// `JOURNAL_PATH_INVALID` or `JOURNAL_WRITE_FAILED`.
    pub fn ensure_directory(&self, path: &str) -> Result<(), CodedError> {
        let location = Path::new(path);
        if location.is_symlink() || (location.exists() && !location.is_dir()) {
            return Err(CodedError::new(
                "JOURNAL_PATH_INVALID: Journal directories must be real directories, not links or files.",
            ));
        }
        if !location.is_dir() {
            let made = DirBuilder::new().mode(0o700).create(path);
            if let Err(error) = &made {
                if !location.is_dir() {
                    let why = directory::reason(error);
                    let why = if why.is_empty() {
                        "the parent directory is not writable".to_owned()
                    } else {
                        why
                    };

                    return Err(CodedError::new(format!(
                        "JOURNAL_WRITE_FAILED: Molly could not create {path} ({why}). Check free disk space and that {} is writable.",
                        directory::dirname(path)
                    )));
                }
            }
        }

        self.validate_directory(path)?;
        // A directory made earlier with wider access loses group and other access; owner bits stay.
        if let Ok(metadata) = fs::metadata(path) {
            let mode = metadata.mode() & 0o777;
            if mode & 0o077 != 0 {
                let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode & 0o700));
            }
        }

        Ok(())
    }

    /// `validateDirectory($path)`.
    ///
    /// # Errors
    ///
    /// `JOURNAL_PATH_INVALID` when the path is a link, is not a directory, or is not its own real path.
    pub fn validate_directory(&self, path: &str) -> Result<(), CodedError> {
        let location = Path::new(path);
        if location.is_symlink()
            || !location.is_dir()
            || directory::realpath(path).as_deref() != Some(path)
        {
            return Err(invalid_directory());
        }

        Ok(())
    }

    /// `validateFile($path)`: an existing destination must be a regular file with one link.
    ///
    /// # Errors
    ///
    /// `JOURNAL_PATH_INVALID`.
    pub fn validate_file(&self, path: &str) -> Result<(), CodedError> {
        if let Ok(metadata) = fs::symlink_metadata(path) {
            if !metadata.file_type().is_file() || metadata.nlink() != 1 {
                return Err(CodedError::new(
                    "JOURNAL_PATH_INVALID: The journal destination must be a regular file without links.",
                ));
            }
        }

        Ok(())
    }

    /// `replaceFile($path, $contents, $expectedHash)`: replace atomically, refusing when the
    /// file changed since it was read.
    ///
    /// # Errors
    ///
    /// `JOURNAL_PATH_INVALID` or `JOURNAL_WRITE_FAILED`.
    pub fn replace_file(
        &self,
        path: &str,
        contents: &[u8],
        expected: &Expected,
    ) -> Result<(), CodedError> {
        let parent = directory::dirname(path);
        self.ensure_directory(&parent)?;
        self.validate_file(path)?;

        let check = || -> Result<(), CodedError> {
            self.validate_directory(&parent)?;
            self.validate_file(path)?;

            let current = Path::new(path)
                .is_file()
                .then(|| fs::read(path).ok().map(|bytes| sha256_hex(&bytes)))
                .flatten();
            match expected {
                Expected::Absent if current.is_some() => Err(changed_during_export()),
                Expected::Hash(hash) if current.as_ref() != Some(hash) => {
                    Err(changed_during_export())
                }
                _ => Ok(()),
            }
        };
        directory::replace_file(path, contents, "JOURNAL_WRITE_FAILED", 0o600, Some(&check))?;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));

        self.validate_file(path)
    }

    /// `prepareMollyDirectory($root)`: `.molly` exists privately and its `.gitignore` ends with `*`.
    ///
    /// # Errors
    ///
    /// `WORKSPACE_PATH_ESCAPE`, `JOURNAL_PATH_INVALID` or `JOURNAL_WRITE_FAILED`.
    pub fn prepare_molly_directory(&self, root: &str) -> Result<(), CodedError> {
        let folder = format!("{}/.molly", root.trim_end_matches('/'));
        directory::molly(root, "")?;
        self.ensure_directory(&folder)?;

        let gitignore = format!("{folder}/.gitignore");
        let existing = if Path::new(&gitignore).is_file() {
            self.validate_file(&gitignore)?;
            Some(fs::read(&gitignore).map_err(|_| {
                CodedError::new(
                    "JOURNAL_WRITE_FAILED: Molly could not read an existing journal support file.",
                )
            })?)
        } else {
            self.validate_file(&gitignore)?;
            None
        };

        let current = existing.clone().unwrap_or_default();
        let kept = current
            .iter()
            .rposition(|byte| *byte != b'\r' && *byte != b'\n')
            .map_or(0, |position| position + 1);
        let trimmed = current.get(..kept).unwrap_or_default();
        let last_line = trimmed
            .rsplit(|byte| *byte == b'\n')
            .next()
            .unwrap_or_default();
        if last_line == b"*" {
            return Ok(());
        }

        let mut contents = current.clone();
        if existing.is_some() && !current.ends_with(b"\n") {
            contents.push(b'\n');
        }
        contents.extend(b"*\n");
        let expected = existing
            .as_deref()
            .map_or(Expected::Absent, |bytes| Expected::Hash(sha256_hex(bytes)));

        self.replace_file(&gitignore, &contents, &expected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_the_known_digest() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn an_existing_directory_loses_group_and_other_access_and_keeps_its_owner_bits() {
        let root =
            std::env::temp_dir().join(format!("molly-journal-writer-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("root");
        let root = fs::canonicalize(&root).expect("real root");
        for (name, before, after) in [("open", 0o755, 0o700), ("read-only", 0o555, 0o500)] {
            let path = root.join(name);
            fs::create_dir(&path).expect("directory");
            fs::set_permissions(&path, fs::Permissions::from_mode(before)).expect("mode");

            JournalWriter
                .ensure_directory(path.to_str().expect("path"))
                .expect("ensure");

            assert_eq!(fs::metadata(&path).expect("metadata").mode() & 0o777, after);
        }
        fs::remove_dir_all(&root).expect("clean up");
    }
}
