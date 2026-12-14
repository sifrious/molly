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
/// end. The paths begin at `root`, and those in the answer at the root of the repository.
fn sources(list: &str, root: &Path) -> Vec<String> {
    list.lines()
        .filter_map(|line| {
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

#[cfg(test)]
mod tests;
