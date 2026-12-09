//! Port of `PackFiles::path` in `src/Seams/PackFiles.php`: where an instruction file may live.

use std::path::{Path, PathBuf};

use crate::SeamError;

/// True when `relative` matches PHP's `~\A[a-zA-Z0-9_-]+(?:[./][a-zA-Z0-9_-]+)*\z~D`.
pub fn is_allowed_relative_path(relative: &str) -> bool {
    if relative.is_empty() {
        return false;
    }

    let mut expecting_segment = true;
    let mut seen_segment = false;

    for c in relative.chars() {
        if expecting_segment {
            // Leading separator or consecutive separator is not allowed.
            if c == '/' || c == '.' {
                return false;
            }
            // Segment character must be ASCII alphanumeric or '_' or '-'.
            if !(c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                return false;
            }
            expecting_segment = false;
            seen_segment = true;
        } else {
            // We are inside a segment.
            if c == '/' || c == '.' {
                expecting_segment = true;
            } else if !(c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                return false;
            }
        }
    }

    // Must end in a segment, not a separator.
    !expecting_segment && seen_segment
}

/// Join `relative` onto `root`, refusing disallowed paths and any segment that is a symlink.
pub fn resolve_pack_path(root: &Path, relative: &str) -> Result<PathBuf, SeamError> {
    if !is_allowed_relative_path(relative) {
        return Err(SeamError::new(
            "PATH_OUTSIDE_WORKSPACE",
            "Use a relative path without hidden segments or traversal.",
            relative,
        ));
    }

    let mut path = root.to_path_buf();
    for piece in relative.split('/') {
        path.push(piece);
        match std::fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(SeamError::new(
                    "PATH_OUTSIDE_WORKSPACE",
                    "Instruction files cannot pass through symbolic links.",
                    relative,
                ));
            }
            _ => {}
        }
    }

    Ok(path)
}
