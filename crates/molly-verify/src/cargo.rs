//! One `cargo test`: the test programs that it has, and what each of them did. Cargo says the
//! first before any of them runs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::command::{Output, Scrubber, run_command};
use crate::contain::Containment;
use crate::listed::listed;
use crate::manifests::Manifests;
use crate::protected::{changed, digests, protected_files};
use crate::ran::{Program, programs};
use crate::runner::is_cargo_test;
use crate::{Request, VerificationCommand};

/// The place of Cargo's workspace in the repository for each manifest that a command names, or
/// why the list of test programs does not count.
pub(crate) type Roots = BTreeMap<Vec<String>, Result<PathBuf, String>>;

/// The words of a command that name a manifest. None of them when it is the one at the root.
///
/// `-C` sends Cargo to another directory. `cargo metadata` refuses the option at the end of the
/// question, so nobody knows the workspace then.
///
/// A short option with more in the same word goes to Cargo as it stands.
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
        if word.starts_with("--manifest-path=")
            || (word.len() > 2
                && (word.starts_with("-m") || word.starts_with("-C") || word.starts_with("-r")))
        {
            result.push(word.clone());
            return result;
        }
        index += 1;
    }
    result
}

/// Ask Cargo what the manifests of the task say. It reads them and runs nothing.
pub(crate) fn roots(
    request: &Request<'_>,
    workspace: &Path,
    scrub: &Scrubber,
    contain: &Containment,
) -> Roots {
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
        let output = run_command(workspace, request.scratch, &question, &[], scrub, contain);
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

/// Let Cargo compile and name the test programs with `--no-run`, between two looks at the
/// protected files. Gives its output, and the protected files that changed meanwhile, or why
/// nobody knows which files are protected.
fn compile(
    request: &Request<'_>,
    workspace: &Path,
    command: &VerificationCommand,
    scrub: &Scrubber,
    contain: &Containment,
) -> (Output, Result<Vec<String>, String>) {
    let mut first_cmd = command.clone();
    if let Some(index) = first_cmd.cmd.iter().position(|word| word == "test") {
        first_cmd.cmd.insert(index + 1, "--no-run".to_owned());
    }
    match protected_files(request) {
        Err(error) => {
            let output = run_command(workspace, request.scratch, &first_cmd, &[], scrub, contain);
            (output, Err(error))
        }
        Ok(files) => {
            let before = digests(workspace, &files);
            let output = run_command(workspace, request.scratch, &first_cmd, &[], scrub, contain);
            let after = digests(workspace, &files);
            (output, Ok(changed(&before, &after)))
        }
    }
}

/// Why the first run of a command is no list of test programs to go by: it failed, it left a
/// process behind, the sweep of its sandbox did not end, or compiling changed a protected file.
/// `None` when it is one.
fn no_list(first: &Output, moved: Result<Vec<String>, String>) -> Option<String> {
    let sweep = &first.record["sweep"];
    if first.record.get("exit_code") != Some(&serde_json::json!(0))
        || first.record.get("escaped_group") == Some(&serde_json::json!(true))
        || sweep["error"].is_string()
        || sweep["left_running"].as_u64().is_some_and(|left| left > 0)
    {
        return Some("it has no list of test programs".to_owned());
    }
    match moved {
        Err(error) => Some(format!("the protected files are not known: {error}")),
        Ok(files) if !files.is_empty() => Some(format!(
            "compiling changed {}, so the test programs did not run",
            files.join(", ")
        )),
        Ok(_) => None,
    }
}

/// Run a `cargo test`. The output is the one of the whole command, also when it has nothing to run.
pub(crate) fn run_cargo_test(
    request: &Request<'_>,
    workspace: &Path,
    command: &VerificationCommand,
    roots: &Roots,
    scrub: &Scrubber,
    contain: &Containment,
) -> (Output, Result<Vec<Program>, String>) {
    let started = Instant::now();
    let run = |cmd: &VerificationCommand| {
        run_command(workspace, request.scratch, cmd, &[], scrub, contain)
    };
    if command.cmd.iter().any(|word| word == "--doc") {
        return (
            run(command),
            Err("Cargo does not list doc tests".to_owned()),
        );
    }
    let (first_output, moved) = compile(request, workspace, command, scrub, contain);
    if let Some(reason) = no_list(&first_output, moved) {
        let mut output = first_output;
        output.record["cmd"] = serde_json::json!(command.cmd);
        return (output, Err(reason));
    }
    let stderr = String::from_utf8_lossy(&first_output.stderr);
    let list_result = match roots.get(&manifest(&command.cmd)) {
        Some(Ok(root)) => listed(&stderr, workspace, root),
        Some(Err(reason)) => Err(reason.clone()),
        None => Err(format!(
            "no workspace root for the manifest of {:?}",
            command.cmd
        )),
    };
    let mut second = command.clone();
    second.timeout_s = command
        .timeout_s
        .saturating_sub(started.elapsed().as_secs() + 1);
    let mut output = run(&second);
    output.record["duration_ms"] = serde_json::json!(started.elapsed().as_millis());
    let programs_result = list_result.and_then(|listed| listed_programs(&output, &listed));
    (output, programs_result)
}

/// What the listed programs did in this run. Cargo names the doc tests of each crate with
/// `Doc-tests`.
fn listed_programs(output: &Output, listed: &[Vec<String>]) -> Result<Vec<Program>, String> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let documents = stderr
        .lines()
        .filter(|line| line.trim_start().starts_with("Doc-tests "))
        .count();
    programs(&stdout, listed, documents)
        .ok_or_else(|| "the parts of the output do not fit the test programs".to_owned())
}

#[cfg(test)]
mod tests;
