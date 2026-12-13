//! What the commands of a PHP task need besides a checkout: the packages in `vendor/`, an
//! empty home directory, and the number of tests that the frozen base has.

use std::collections::BTreeMap;
use std::path::Path;

use crate::cases::Case;
use crate::command::Scrubber;
use crate::{Request, Run};

/// The number of cases of each protected class, for each test runner that the task uses. The
/// key is the program, such as `vendor/bin/pest`.
pub(crate) type Counts = BTreeMap<String, BTreeMap<String, usize>>;

/// Why a task cannot be verified: the name of the check, and the blocker.
pub(crate) type Refusal = (&'static str, String);

/// Bring `vendor/` into the workspace, and count the protected tests in a checkout of their
/// own, which the candidate never touches. Does nothing when no command runs a program from
/// `vendor/`. Has to run before any command of the task.
pub(crate) fn prepare(
    _request: &Request<'_>,
    _workspace: &Path,
    _scrub: &Scrubber,
    _run: &mut Run,
) -> Result<Counts, Refusal> {
    Err(("vendor", "the preparation is not written yet".to_owned()))
}

/// The cases in the report that a run wrote to `file`. A name can hold a path of this
/// machine, so it goes through `scrub`.
pub(crate) fn read_report(_file: &Path, _scrub: &Scrubber) -> Result<Vec<Case>, String> {
    Err("the report is not read yet".to_owned())
}

#[cfg(test)]
mod tests;
