//! The test programs of a `cargo test`, and the source files in each of them, before one runs.
//! `cargo test --no-run` names the programs, and the compiler writes a list of the source files
//! beside each one. Neither format is promised.

use std::path::{Component, Path};

/// The name and the path of each program in what `cargo test --no-run` printed, in the order in
/// which Cargo runs them: `Executable tests/a.rs (/target/a-1)`.
fn executables(stderr: &str) -> Vec<(&str, &str)> {
    stderr
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let rest = line.strip_prefix("Executable ")?;
            let (name, path) = rest.split_once(" (")?;
            let path = path.strip_suffix(')')?;
            Some((name, path))
        })
        .collect()
}

/// The source files in a list of the compiler. Each one has a line of its own with a colon at the
/// end. A line with `#` at its beginning is a comment. The paths begin at `root`, and those in the
/// answer at the root of the repository.
fn sources(list: &str, root: &Path) -> Vec<String> {
    list.lines()
        .filter_map(|line| {
            if line.starts_with('#') {
                return None;
            }
            let file = line.strip_suffix(':')?;
            let file = file.replace("\\ ", " ");
            Some(plain(&root.join(file)))
        })
        .collect()
}

/// A path without `..`, and with `/` between its parts.
fn plain(path: &Path) -> String {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(part),
            Component::ParentDir => {
                parts.pop();
            }
            _ => {}
        }
    }
    parts
        .iter()
        .map(|part| part.to_string_lossy().into_owned())
        .collect::<Vec<String>>()
        .join("/")
}

/// The source files of each program that `cargo test --no-run` named, or why nobody knows them.
/// `root` is the place of Cargo's workspace in the repository.
pub(crate) fn listed(
    stderr: &str,
    workspace: &Path,
    root: &Path,
) -> Result<Vec<Vec<String>>, String> {
    let programs = executables(stderr);
    if programs.is_empty() {
        return Err("Cargo named no test program".to_owned());
    }
    let mut found = Vec::new();
    for (name, path) in programs {
        let list = workspace.join(path).with_extension("d");
        let text = std::fs::read_to_string(&list)
            .map_err(|error| format!("the source files of {name} are not known: {error}"))?;
        let files = sources(&text, root);
        if files.is_empty() {
            return Err(format!(
                "the source files of {name} are not known: the list of the compiler names none"
            ));
        }
        found.push(files);
    }
    Ok(found)
}

#[cfg(test)]
mod tests;
