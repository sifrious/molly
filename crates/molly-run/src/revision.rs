//! The frozen base that comes from a commit of a real repository. A task names the commit by its
//! full id, so its file says exactly what a run works on.

use crate::Task;

/// Why a run cannot work with the `revision` of this task, if it cannot.
pub(crate) fn problem(_task: &Task) -> Option<String> {
    None
}

/// The paths of a commit that the copy of a run leaves out. `listing` is what
/// `git ls-tree -r -z` says about the commit. The rules are the ones for a directory.
///
/// # Errors
///
/// Returns why no run can work with this commit.
fn paths_left_out(_listing: &str) -> Result<Vec<String>, String> {
    Ok(Vec::new())
}
