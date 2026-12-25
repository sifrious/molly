//! Molly's Rust crates import no Burdgen package. Bloom reads the task contract as JSON, so no
//! crate in this workspace needs Burdgen's code. Docs and fixtures may still name it.

use std::path::{Path, PathBuf};

/// The name, split so this file does not match itself.
fn needle() -> String {
    ["burd", "gen"].concat()
}

fn root() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

/// Every file under `directory` whose name ends with `suffix`, skipping build output.
fn files(directory: &Path, suffix: &str, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() && name != "target" && !name.starts_with('.') {
            files(&path, suffix, found);
        } else if name.ends_with(suffix) {
            found.push(path);
        }
    }
}

#[test]
fn no_manifest_and_no_lock_entry_names_burdgen() {
    let root = root();
    let mut manifests = vec![root.join("Cargo.toml"), root.join("Cargo.lock")];
    files(&root.join("crates"), "Cargo.toml", &mut manifests);
    assert!(manifests.len() > 10, "{manifests:?}");
    for manifest in manifests {
        let text = std::fs::read_to_string(&manifest).expect("a manifest");
        assert!(
            !text.to_lowercase().contains(&needle()),
            "{} names {}",
            manifest.display(),
            needle()
        );
    }
}

#[test]
fn no_rust_source_imports_burdgen() {
    let mut sources = Vec::new();
    files(&root().join("crates"), ".rs", &mut sources);
    assert!(sources.len() > 100, "{}", sources.len());
    let imports = [
        format!("use {}", needle()),
        format!("extern crate {}", needle()),
        format!("{}::", needle()),
    ];
    for source in sources {
        let text = std::fs::read_to_string(&source).expect("a source file");
        for import in &imports {
            assert!(!text.contains(import), "{} has {import}", source.display());
        }
    }
}

#[test]
fn molly_bloom_does_not_mention_burdgen_at_all() {
    let crate_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut sources = vec![crate_root.join("Cargo.toml")];
    files(&crate_root.join("src"), ".rs", &mut sources);
    for source in sources {
        let text = std::fs::read_to_string(&source).expect("a source file");
        assert!(
            !text.to_lowercase().contains(&needle()),
            "{} mentions {}",
            source.display(),
            needle()
        );
    }
}
