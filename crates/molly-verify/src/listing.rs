//! The tests of the frozen base, as Pest or PHPUnit lists them.

use std::collections::BTreeMap;
use std::path::Path;

use crate::VerificationCommand;
use crate::command::Scrubber;
use crate::runner::Php;

/// The number of cases of each class in `files`, as the program of `command` lists them in the
/// checkout `base`. Or the blocker that says why there is no such list.
pub(crate) fn list_cases(
    _base: &Path,
    _scratch: &Path,
    _command: &VerificationCommand,
    _program: Php,
    _files: &[String],
    _scrub: &Scrubber,
) -> Result<BTreeMap<String, usize>, String> {
    Err("the list is not written yet".to_owned())
}

#[cfg(test)]
mod tests;
