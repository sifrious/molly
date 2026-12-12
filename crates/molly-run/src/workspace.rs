//! The copy of the repository that a run works on.

use std::path::Path;
use std::process::Command;

use molly_verify::git;
use serde_json::{Value, json};

use crate::{Options, RunError, io};

/// Copy the fixture into a new repository and commit it. Returns the base revision.
///
/// # Errors
///
/// Returns [`RunError::Io`] when copying or git fails.
pub fn materialize(fixture: &Path, repo: &Path) -> Result<String, RunError> {
    copy_tree(fixture, repo)?;

    let steps: [&[&str]; 3] = [
        &["init", "-q", "-b", "base"],
        &["add", "-A"],
        &[
            "-c",
            "user.name=molly",
            "-c",
            "user.email=molly@localhost",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "-m",
            "fixture base",
        ],
    ];

    for step in steps {
        git(repo, step).map_err(io("git"))?;
    }

    git(repo, &["rev-parse", "HEAD"])
        .map(|sha| sha.trim().to_owned())
        .map_err(io("git rev-parse"))
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), RunError> {
    std::fs::create_dir_all(to).map_err(io("mkdir"))?;

    for entry in std::fs::read_dir(from).map_err(io("read fixture"))? {
        let entry = entry.map_err(io("read fixture"))?;
        let kind = entry.file_type().map_err(io("read fixture"))?;
        let target = to.join(entry.file_name());

        if kind.is_symlink() {
            return Err(RunError::Io(format!(
                "fixture contains a symlink: {}",
                entry.path().display()
            )));
        } else if kind.is_dir() {
            if entry.file_name() != "target" {
                copy_tree(&entry.path(), &target)?;
            }
        } else {
            std::fs::copy(entry.path(), &target).map_err(io("copy"))?;
        }
    }

    Ok(())
}

pub(crate) fn call_verifier(
    options: &Options,
    repo: &Path,
    base: &str,
    task: &Path,
    attempt_dir: &Path,
) -> Value {
    let output = Command::new(&options.verifier)
        .arg("verify")
        .arg("--repo")
        .arg(repo)
        .arg("--base")
        .arg(base)
        .arg("--candidate-base")
        .arg(base)
        .arg("--task")
        .arg(task)
        .arg("--diff")
        .arg(attempt_dir.join("candidate.diff"))
        .arg("--out")
        .arg(attempt_dir)
        .output();

    match output {
        Ok(output) => serde_json::from_slice(&output.stdout).unwrap_or_else(
            |_| json!({"outcome": "NOT_RUN", "blockers": ["verifier_output_unreadable"]}),
        ),
        Err(error) => {
            json!({"outcome": "NOT_RUN", "blockers": [format!("verifier_unavailable: {error}")]})
        }
    }
}
