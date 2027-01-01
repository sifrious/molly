//! Molly works without Merry. No manifest may require it, no source may import it, and a
//! hand-off from another program is valid. Docs, comments and fixtures may still name it.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// The name, split so this file does not match itself.
fn needle() -> String {
    ["mer", "ry"].concat()
}

fn root() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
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
fn no_manifest_or_lock_file_names_merry() {
    let root = root();
    let mut manifests: Vec<PathBuf> = [
        "Cargo.toml",
        "Cargo.lock",
        "composer.json",
        "composer.lock",
        "package.json",
        "package-lock.json",
    ]
    .iter()
    .map(|name| root.join(name))
    .collect();
    files(&root.join("crates"), "Cargo.toml", &mut manifests);
    assert!(manifests.len() > 15, "{manifests:?}");
    for manifest in manifests {
        assert!(
            !read(&manifest).to_lowercase().contains(&needle()),
            "{} names {}",
            manifest.display(),
            needle()
        );
    }
}

#[test]
fn no_source_imports_merry() {
    let root = root();
    let mut rust = Vec::new();
    files(&root.join("crates"), ".rs", &mut rust);
    assert!(rust.len() > 100, "{}", rust.len());
    let imports = [
        format!("use {}", needle()),
        format!("extern crate {}", needle()),
        format!("{}::", needle()),
    ];
    for source in rust {
        let text = read(&source);
        for import in &imports {
            assert!(!text.contains(import), "{} has {import}", source.display());
        }
    }

    let mut php = Vec::new();
    for directory in ["src", "config", "routes", "database"] {
        files(&root.join(directory), ".php", &mut php);
    }
    assert!(php.len() > 100, "{}", php.len());
    for source in php {
        assert!(
            !read(&source).to_lowercase().contains(&needle()),
            "{} names {}",
            source.display(),
            needle()
        );
    }
}

#[test]
fn a_hand_off_from_another_program_is_valid() {
    let wave0 = root().join("contracts/wave0");
    let json = |relative: &str| -> Value {
        serde_json::from_str(&read(&wave0.join(relative))).expect("JSON")
    };
    let common = json("schemas/common.schema.json");
    let mut schema = json("schemas/handoff.schema.json");
    let definitions = schema["$defs"].as_object_mut().expect("definitions");
    for (name, definition) in common["$defs"].as_object().expect("definitions") {
        definitions.insert(name.clone(), definition.clone());
    }
    let text = schema
        .to_string()
        .replace("common.schema.json#/$defs/", "#/$defs/");
    let schema: Value = serde_json::from_str(&text).expect("JSON");
    let validator = jsonschema::validator_for(&schema).expect("the schema compiles");

    let handoff = json("fixtures/handoff/other-caller.json");
    assert!(!handoff.to_string().to_lowercase().contains(&needle()));
    let errors: Vec<String> = validator
        .iter_errors(&handoff)
        .map(|error| error.to_string())
        .collect();
    assert!(errors.is_empty(), "{errors:?}");

    // A hand-off that names the program as its producer still needs the program's own fields.
    let own = json("fixtures/handoff/minimal.json");
    assert!(validator.is_valid(&own));
    for (object, field) in [
        ("producer", format!("{}_commit", needle())),
        ("dispatch", format!("{}_folder", needle())),
    ] {
        let mut without = own.clone();
        without[object]
            .as_object_mut()
            .expect(object)
            .remove(&field);
        assert!(!validator.is_valid(&without), "{object}.{field}");
    }
}
