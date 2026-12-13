//! The copy of `vendor/`, where Composer installs the packages of a PHP project.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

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
pub(crate) fn copy_vendor(from: &Path, to: &Path) -> io::Result<Vec<PathBuf>> {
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

#[cfg(test)]
mod tests;
