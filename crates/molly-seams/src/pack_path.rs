//! Port of `PackFiles::path` in `src/Seams/PackFiles.php`: where an instruction file may live.

use std::path::{Path, PathBuf};

use crate::SeamError;

/// True when `relative` matches PHP's `~\A[a-zA-Z0-9_-]+(?:[./][a-zA-Z0-9_-]+)*\z~D`.
pub fn is_allowed_relative_path(_relative: &str) -> bool {
    todo!("MME-9512 loop task seams-pack-path")
}

/// Join `relative` onto `root`, refusing disallowed paths and any segment that is a symlink.
pub fn resolve_pack_path(_root: &Path, _relative: &str) -> Result<PathBuf, SeamError> {
    todo!("MME-9512 loop task seams-pack-path")
}
