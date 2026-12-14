//! The frozen base that comes from a commit of a real repository. A task names the commit by its
//! full id, so its file says exactly what a run works on.

use std::path::Path;

use crate::Task;
use crate::is_left_out;
use crate::workspace::left_out;
use molly_verify::needs_vendor;

/// Why a run cannot work with the `revision` of this task, if it cannot.
pub(crate) fn problem(task: &Task) -> Option<String> {
    let Some(revision) = &task.revision else {
        return None;
    };
    if !is_full_id(revision) {
        return Some(format!(
            "revision is {revision}. Give the full id of a commit, 40 or 64 characters of 0-9 and a-f, because a name can mean another commit tomorrow. This prints the id: git rev-parse '{revision}^{{commit}}'"
        ));
    }
    for command in &task.verification {
        if needs_vendor(&command.cmd) {
            let program = &command.cmd[0];
            return Some(format!(
                "verification runs {program}, and a commit does not have the packages that Composer installs. Leave out revision, and give the task a copy of the repository with its vendor/."
            ));
        }
    }
    None
}

/// Whether `text` is the full id of a commit: 40 or 64 lowercase hex bytes.
fn is_full_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64)
        && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The sentence that both refusals end with.
const LEFT_OUT_REVISION: &str = "Leave out revision, and give the task a copy of the repository without it.";

/// The paths of a commit that the copy of a run leaves out. `listing` is what
/// `git ls-tree -r -z` says about the commit. The rules are the ones for a directory.
///
/// # Errors
///
/// Returns why no run can work with this commit.
fn paths_left_out(listing: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for entry in listing.split_terminator('\0') {
        let Some((meta, path)) = entry.split_once('\t') else {
            continue;
        };
        let is_link = meta.starts_with("120000 ");
        let is_submodule = meta.starts_with("160000 ");
        if stays_out(path, is_link) {
            out.push(path.to_owned());
        } else if is_link {
            return Err(format!(
                "{path} is a link in this commit, and a run works without links. {LEFT_OUT_REVISION}"
            ));
        } else if is_submodule {
            return Err(format!(
                "{path} is a submodule in this commit, and its files are in another repository. {LEFT_OUT_REVISION}"
            ));
        }
    }
    Ok(out)
}

/// Whether the copy of a directory leaves `path` out. `is_link` says whether the entry is a link.
fn stays_out(path: &str, is_link: bool) -> bool {
    let inside_vendor = Path::new(path)
        .parent()
        .map_or(false, |parent| parent.starts_with("vendor"));
    if inside_vendor {
        is_link
            || Path::new(path)
                .file_name()
                .map_or(false, |name| left_out(name, false))
    } else {
        is_left_out(path)
    }
}

#[cfg(test)]
mod tests;
