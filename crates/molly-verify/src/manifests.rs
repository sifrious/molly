//! What `cargo metadata` reads in the manifests. A candidate cannot change them.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub(crate) struct Manifests {
    packages: Vec<Package>,
    /// The directory from which the compiler counts its paths.
    workspace_root: PathBuf,
}

#[derive(Debug, Deserialize)]
struct Package {
    manifest_path: PathBuf,
    dependencies: Vec<Dependency>,
    targets: Vec<Target>,
}

#[derive(Debug, Deserialize)]
struct Dependency {
    /// `build`, `dev` or nothing.
    kind: Option<String>,
    /// The directory of a package that is on this disk.
    path: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
struct Target {
    kind: Vec<String>,
    /// The file in which its code begins.
    src_path: PathBuf,
}

impl Package {
    /// The directory that holds this package's manifest.
    fn directory(&self) -> Option<PathBuf> {
        self.manifest_path.parent().map(|dir| dir.to_path_buf())
    }

    /// The places of the dependencies of one kind (`None` means no kind).
    fn uses(&self, kind: Option<&str>) -> Vec<PathBuf> {
        self.dependencies
            .iter()
            .filter_map(|dep| {
                if dep.kind.as_deref() == kind {
                    dep.path.clone()
                } else {
                    None
                }
            })
            .collect()
    }
}

impl Manifests {
    /// The places of the code that runs while Cargo compiles: the file of a build script, the
    /// directory of a procedural macro, the directory of what a build script uses, and what these
    /// use.
    fn early(&self) -> BTreeSet<PathBuf> {
        let mut set = BTreeSet::new();
        for package in &self.packages {
            for target in &package.targets {
                if target.kind.iter().any(|kind| kind == "proc-macro") {
                    set.extend(package.directory());
                }
                if target.kind.iter().any(|kind| kind == "custom-build") {
                    set.insert(target.src_path.clone());
                }
            }
            for path in package.uses(Some("build")) {
                set.insert(path);
            }
        }
        loop {
            let before = set.len();
            for package in &self.packages {
                let Some(dir) = package.directory() else {
                    continue;
                };
                if !set.contains(&dir) {
                    continue;
                }
                for path in package.uses(None) {
                    set.insert(path);
                }
            }
            if set.len() == before {
                break;
            }
        }
        set
    }

    /// The place of Cargo's workspace in the repository. Or why the list of its test programs does
    /// not count: the code in one of the `files` runs before there is a list. `repository` has no
    /// link in its path, like the paths of Cargo.
    pub(crate) fn root(&self, repository: &Path, files: &[String]) -> Result<PathBuf, String> {
        let early = self.early();
        for file in files {
            let whole = repository.join(file);
            if early.iter().any(|dir| whole.starts_with(dir)) {
                return Err(format!(
                    "{file} runs while Cargo compiles, so it can change the list of test programs"
                ));
            }
        }
        let relative = self
            .workspace_root
            .strip_prefix(repository)
            .map_err(|_| "the workspace of Cargo is not in the repository".to_owned())?;
        Ok(relative.to_path_buf())
    }
}

#[cfg(test)]
mod tests;
