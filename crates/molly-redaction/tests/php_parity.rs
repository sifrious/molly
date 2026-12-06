//! The Rust redactor against the corpus PHP's `SecretRedactor` generated.
//!
//! `resources/parity/redaction/expected.json` is written by
//! `php scripts/parity/redaction.php --write` from `cases.json`. Pest checks the PHP class
//! against the same file in `tests/Unit/SecretRedactorParityTest.php`.

use std::path::{Path, PathBuf};

use molly_redaction::{DotenvError, EnvPair, Redactor, WorkspaceEnv, read_workspace_env};
use serde_json::Value;
use sha2::{Digest, Sha256};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn corpus_dir() -> PathBuf {
    repo_root().join("resources/parity/redaction")
}

fn manifest() -> Value {
    let bytes =
        std::fs::read(corpus_dir().join("expected.json")).expect("expected.json is readable");

    serde_json::from_slice(&bytes).expect("expected.json is valid JSON")
}

fn digest(path: &Path) -> String {
    format!(
        "{:x}",
        Sha256::digest(std::fs::read(path).expect("file is readable"))
    )
}

fn pairs(case: &Value, field: &str) -> Vec<EnvPair> {
    case[field]
        .as_array()
        .expect("pairs is a list")
        .iter()
        .map(|pair| {
            (
                pair[0].as_str().expect("name is a string").to_owned(),
                pair[1]
                    .as_str()
                    .expect("value is a string")
                    .as_bytes()
                    .to_vec(),
            )
        })
        .collect()
}

/// A workspace directory for one case, removed when dropped.
struct Workspace(PathBuf);

impl Workspace {
    fn build(name: &str, spec: &Value) -> Self {
        let path =
            std::env::temp_dir().join(format!("molly-redaction-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("workspace is created");
        let content = spec["content"].as_str().unwrap_or_default();

        match spec["kind"].as_str().expect("kind is a string") {
            "file" => std::fs::write(path.join(".env"), content).expect("env is written"),
            "directory" => std::fs::create_dir(path.join(".env")).expect("env dir is created"),
            "symlink" => {
                std::fs::write(path.join("target.env"), content).expect("target is written");
                std::os::unix::fs::symlink(path.join("target.env"), path.join(".env"))
                    .expect("symlink is created");
            }
            "missing" => {}
            other => panic!("unknown workspace kind {other}"),
        }

        Self(path)
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn corpus_was_generated_from_the_current_php_class() {
    let manifest = manifest();

    assert_eq!(
        manifest["source_sha256"].as_str(),
        Some(digest(&repo_root().join("src/Redaction/SecretRedactor.php")).as_str()),
        "SecretRedactor.php changed. Run: php scripts/parity/redaction.php --write"
    );
    assert_eq!(
        manifest["cases_sha256"].as_str(),
        Some(digest(&corpus_dir().join("cases.json")).as_str()),
        "cases.json changed. Run: php scripts/parity/redaction.php --write"
    );
}

#[test]
fn every_case_matches_php() {
    let manifest = manifest();
    let cases = manifest["cases"].as_array().expect("cases is a list");
    let mut mismatches = Vec::new();
    let mut unsupported = 0;

    for case in cases {
        let name = case["name"].as_str().expect("name is a string");
        let workspace =
            (!case["workspace"].is_null()).then(|| Workspace::build(name, &case["workspace"]));
        let read = read_workspace_env(workspace.as_ref().map(|workspace| workspace.0.as_path()));

        if case["rust"].as_str() == Some("unsupported") {
            unsupported += 1;

            if !matches!(read, Err(DotenvError::Unsupported(_))) {
                mismatches.push(format!(
                    "{name}: expected the .env to be unsupported, got {read:?}"
                ));
            }

            continue;
        }

        let workspace_env = match read {
            Ok(workspace_env) => workspace_env,
            Err(error) => {
                mismatches.push(format!("{name}: unexpected {error:?}"));
                continue;
            }
        };

        let environment: Vec<EnvPair> = ["process", "env", "server"]
            .iter()
            .flat_map(|field| pairs(case, field))
            .collect();
        let redactor = Redactor::new(&environment, &workspace_env);
        let input = &case["input"];

        let actual = match case["mode"].as_str().expect("mode is a string") {
            "text" => Value::String(
                String::from_utf8(
                    redactor.text(input.as_str().expect("text is a string").as_bytes()),
                )
                .expect("output is UTF-8"),
            ),
            "value" => redactor.value(input),
            "settings" => redactor.settings(input),
            other => panic!("unknown mode {other}"),
        };

        // Compare as text so key order counts, as it does in PHP arrays.
        let (actual, expected) = (actual.to_string(), case["expected"].to_string());

        if actual != expected {
            mismatches.push(format!("{name}:\n  php  {expected}\n  rust {actual}"));
        }
    }

    assert!(
        mismatches.is_empty(),
        "{} of {} cases differ:\n{}",
        mismatches.len(),
        cases.len(),
        mismatches.join("\n")
    );
    assert!(
        unsupported >= 3,
        "the corpus keeps cases the port must refuse"
    );
}

#[test]
fn the_corpus_covers_every_mode_and_each_workspace_kind() {
    let manifest = manifest();
    let cases = manifest["cases"].as_array().expect("cases is a list");

    for mode in ["text", "value", "settings"] {
        assert!(
            cases.iter().any(|case| case["mode"] == mode),
            "no {mode} case"
        );
    }

    for kind in ["file", "symlink", "directory", "missing"] {
        assert!(
            cases.iter().any(|case| case["workspace"]["kind"] == kind),
            "no {kind} workspace case"
        );
    }
}

#[test]
fn invalid_dotenv_reads_as_an_empty_environment() {
    let workspace = Workspace::build(
        "invalid",
        &serde_json::json!({"kind": "file", "content": "bad name=1\n"}),
    );

    assert_eq!(
        read_workspace_env(Some(&workspace.0)),
        Ok(WorkspaceEnv::Invalid)
    );
}
