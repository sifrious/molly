//! How the dashboard reads one file of a run: a regular file, up to a limit. A file that is
//! there and gives nothing is named, with the reason.

use std::io::{Error, ErrorKind, Result};
use std::path::Path;
use serde_json::{Value, json};

/// A journal has every reply and every diff of a run, and nothing limits a reply.
pub const JOURNAL_LIMIT: u64 = 4 * 1024 * 1024;

/// Molly writes the other files small: the context of the model limits the largest one, the pack.
pub const FILE_LIMIT: u64 = 1024 * 1024;

/// Whether a file of this kind and size is read.
fn allowed(regular: bool, bytes: u64, limit: u64) -> Result<()> {
    if !regular {
        return Err(Error::new(ErrorKind::InvalidInput, "not a regular file"));
    }
    if bytes > limit {
        return Err(Error::new(
            ErrorKind::FileTooLarge,
            format!("too large: {bytes} bytes, the limit is {limit}"),
        ));
    }
    Ok(())
}

/// Whether the file at path may be read, by kind and size.
pub fn check(path: &Path, limit: u64) -> Result<()> {
    let found = std::fs::symlink_metadata(path)?;
    allowed(found.is_file(), found.len(), limit)
}

/// The parsed content of the file, when it is small enough and parses.
fn read<T>(path: &Path, parse: impl FnOnce(&[u8]) -> Option<T>) -> Result<T> {
    check(path, FILE_LIMIT)?;
    let bytes = std::fs::read(path)?;
    parse(&bytes).ok_or_else(|| {
        Error::new(ErrorKind::InvalidData, "it cannot be parsed")
    })
}

/// What the list of unreadable files says about a file, or None when it is simply missing.
pub fn note(path: &Path, error: &Error) -> Option<Value> {
    if error.kind() == ErrorKind::NotFound {
        return None;
    }
    Some(json!({
        "file": path.to_string_lossy(),
        "why": error.to_string(),
    }))
}

/// What parse makes of the file, naming each unreadable one.
pub fn take<T>(
    path: &Path,
    parse: impl FnOnce(&[u8]) -> Option<T>,
    unreadable: &mut Vec<Value>,
) -> Option<T> {
    read(path, parse)
        .inspect_err(|error| unreadable.extend(note(path, error)))
        .ok()
}

/// The JSON object in these bytes, or None for anything else.
pub fn object(bytes: &[u8]) -> Option<Value> {
    serde_json::from_slice(bytes).ok().filter(Value::is_object)
}

/// The files that a bundle.sha256 lists, or None when the bytes hold no list.
pub fn manifest(bytes: &[u8]) -> Option<Vec<Value>> {
    let text = std::str::from_utf8(bytes).ok()?;
    text.lines()
        .map(|line| {
            let (digest, path) = line.split_once("  ")?;
            Some(json!({"file": path, "sha256": digest}))
        })
        .collect::<Option<Vec<Value>>>()
        .filter(|values| !values.is_empty())
}

#[cfg(test)]
mod tests;
