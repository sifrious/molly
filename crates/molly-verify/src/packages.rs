//! The copy of `vendor/`, where Composer installs the packages of a PHP project.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

/// Whether a file holds the secrets of one machine. The name decides it, nothing is read.
#[must_use]
pub fn is_dotenv(_name: &OsStr) -> bool {
    false
}

/// Copy the directory `from` to `to`, without links, `.env` files and `.git` entries. Gives
/// the paths inside of `from` that were left out.
///
/// # Errors
///
/// Returns the error of the disk, also when `from` is not there or is no directory.
pub fn copy_vendor(_from: &Path, _to: &Path) -> io::Result<Vec<PathBuf>> {
    Err(io::Error::other("the copy is not written yet"))
}

#[cfg(test)]
mod tests;
