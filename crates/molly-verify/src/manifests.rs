//! What `cargo metadata` reads in the manifests. A candidate cannot change them.

use std::path::PathBuf;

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
}
