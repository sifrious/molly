//! `ReviewObservations::from()` against PHP on `resources/parity/tarpit-structure`: the packet
//! the reviewer reads for check F, byte for byte.

use std::fs;
use std::path::{Path, PathBuf};

use molly_complexity::structure::compare;
use molly_tarpit::{Files, observations};
use serde_json::Value;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/parity/tarpit-structure")
}

fn walk(base: &Path, directory: &Path, files: &mut Vec<(String, Vec<u8>)>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(base, &path, files);
        } else {
            let relative = path
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .strip_suffix(".case")
                .expect("case files end in .case")
                .to_owned();
            files.push((relative, fs::read(&path).unwrap()));
        }
    }
}

/// Both sides with every path, sorted, as the PHP generator builds them.
fn case(name: &str) -> (Files, Files) {
    let directory = root().join("cases").join(name);
    let (mut before, mut after) = (Vec::new(), Vec::new());
    walk(
        &directory.join("before"),
        &directory.join("before"),
        &mut before,
    );
    walk(
        &directory.join("after"),
        &directory.join("after"),
        &mut after,
    );
    let mut paths: Vec<String> = before
        .iter()
        .chain(after.iter())
        .map(|(p, _)| p.clone())
        .collect();
    paths.sort();
    paths.dedup();
    let pick = |side: &[(String, Vec<u8>)], path: &str| {
        side.iter()
            .find(|(known, _)| known == path)
            .map(|(_, bytes)| bytes.clone())
    };
    let before_files = paths
        .iter()
        .map(|p| (p.clone(), pick(&before, p)))
        .collect();
    let after_files = paths.iter().map(|p| (p.clone(), pick(&after, p))).collect();
    (before_files, after_files)
}

#[test]
fn packets_match_php() {
    let expected: Value =
        serde_json::from_str(&fs::read_to_string(root().join("expected.json")).unwrap()).unwrap();
    let mut mismatches = Vec::new();
    for want in expected["cases"].as_array().unwrap() {
        let name = want["name"].as_str().unwrap();
        if name.starts_with("known-gap-") {
            // PHP's grammar rejects the file; the Rust analyzer measures it. See
            // crates/molly-complexity/tests/structure_parity.rs.
            continue;
        }
        let (before, after) = case(name);
        let result = compare(
            &observations::snapshot(&before),
            &observations::snapshot(&after),
        );
        let packet = observations::from(&result, &before, &after);
        if packet != want["packet"] {
            mismatches.push(format!(
                "{name}:\n  php:  {}\n  rust: {packet}",
                want["packet"]
            ));
        }
        if observations::problem(&packet, &before, &after).is_some() {
            mismatches.push(format!("{name}: the packet is refused for its own files"));
        }
    }
    assert!(
        mismatches.is_empty(),
        "differs from PHP:\n{}",
        mismatches.join("\n")
    );
}
