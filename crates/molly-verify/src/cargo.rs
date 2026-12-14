//! One `cargo test`: the test programs that it has, and what each of them did. Cargo says the
//! first before any of them runs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::command::{Output, Scrubber, run_command};
use crate::manifests::Manifests;
use crate::ran::Program;
use crate::runner::is_cargo_test;
use crate::{Request, VerificationCommand};

/// The place of Cargo's workspace in the repository for each manifest that a command names, or
/// why the list of test programs does not count.
pub(crate) type Roots = BTreeMap<Vec<String>, Result<PathBuf, String>>;

/// The words of a command that name a manifest. None of them when it is the one at the root.
///
/// `-C` sends Cargo to another directory. `cargo metadata` refuses the option at the end of the
/// question, so nobody knows the workspace then.
fn manifest(cmd: &[String]) -> Vec<String> {
    let mut result = Vec::new();
    let mut index = 0;
    while index < cmd.len() {
        let word = &cmd[index];
        if word == "--" {
            break;
        }
        if word == "--manifest-path" || word == "-m" || word == "-C" {
            result.push(word.clone());
            if let Some(next) = cmd.get(index + 1) {
                result.push(next.clone());
            }
            return result;
        }
        if word.starts_with("--manifest-path=") {
            result.push(word.clone());
            return result;
        }
        index += 1;
    }
    result
}

/// Ask Cargo what the manifests of the task say. It reads them and runs nothing.
pub(crate) fn roots(request: &Request<'_>, workspace: &Path, scrub: &Scrubber) -> Roots {
    let mut roots = Roots::new();
    let repository = std::fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
    for command in &request.task.verification {
        if !is_cargo_test(&command.cmd) {
            continue;
        }
        let key = manifest(&command.cmd);
        if roots.contains_key(&key) {
            continue;
        }
        let mut question_cmd: Vec<String> = Vec::new();
        if let Some(program) = command.cmd.first() {
            question_cmd.push(program.clone());
        }
        question_cmd.push("metadata".to_string());
        question_cmd.push("--no-deps".to_string());
        question_cmd.push("--offline".to_string());
        question_cmd.push("--format-version".to_string());
        question_cmd.push("1".to_string());
        question_cmd.extend(key.iter().cloned());
        let question = VerificationCommand {
            cmd: question_cmd,
            ..command.clone()
        };
        let output = run_command(workspace, request.scratch, &question, &[], scrub);
        let value = match serde_json::from_slice::<Manifests>(&output.stdout) {
            Ok(manifests) => manifests.root(&repository, &request.task.authorized_files),
            Err(error) => Err(format!(
                "the answer of cargo metadata cannot be read: {error}"
            )),
        };
        roots.insert(key, value);
    }
    roots
}

/// Run a `cargo test`. The output is the one of the whole command, also when it has nothing to run.
pub(crate) fn run_cargo_test(
    request: &Request<'_>,
    workspace: &Path,
    command: &VerificationCommand,
    _roots: &Roots,
    scrub: &Scrubber,
) -> (Output, Result<Vec<Program>, String>) {
    let output = run_command(workspace, request.scratch, command, &[], scrub);
    (output, Ok(Vec::new()))
}

#[cfg(test)]
mod tests;
