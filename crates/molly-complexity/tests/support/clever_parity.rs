//! Shared by the Clever parity tests in `molly-complexity` (library) and `molly-core` (binary).
//!
//! The goldens in `resources/parity/clever/goldens` are what PHP's Clever commands wrote for the
//! fixtures `scripts/parity/clever-fixtures.sh` builds. Only two fields differ on every run,
//! `generated_at` and each probe's `duration_ms`, and `normalize` replaces exactly those.
//! `package_version` is given to the Rust side explicitly, so it needs no replacement here.
//! Regenerate the goldens with `CLEVER_PARITY_WRITE=1 vendor/bin/pest tests/Feature/CleverParityTest.php`.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use molly_complexity::CleverConfig;
use serde_json::Value;

pub const GENERATED_AT: &str = "1970-01-01T00:00:00+00:00";

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn parity_dir() -> PathBuf {
    repo_root().join("resources/parity/clever")
}

pub fn read_json(path: &Path) -> Value {
    let bytes = std::fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// A temporary directory removed when dropped.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let directory = std::env::temp_dir().join(format!(
            "molly-clever-{label}-{}-{nanos}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&directory).expect("create the temporary directory");

        TempDir(directory.canonicalize().unwrap_or(directory))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Build the fixture repositories with the same script PHP's goldens were made from.
pub fn build_fixtures(into: &Path) {
    let fixtures = into.join("fixtures");
    let output = Command::new("bash")
        .arg(repo_root().join("scripts/parity/clever-fixtures.sh"))
        .arg(&fixtures)
        .output()
        .expect("run bash");

    assert!(
        output.status.success(),
        "clever-fixtures.sh failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

pub struct Scenario {
    pub name: String,
    pub fixture: String,
    pub root: String,
    pub config: Vec<(String, Value)>,
    pub steps: Vec<String>,
    pub seed_report: Option<String>,
    pub enabled: bool,
}

pub struct Manifest {
    pub app_name: String,
    pub environment: String,
    pub package_version: String,
    pub scenarios: Vec<Scenario>,
}

pub fn manifest() -> Manifest {
    let document = read_json(&parity_dir().join("scenarios.json"));
    let text = |value: &Value| value.as_str().expect("a string").to_owned();

    Manifest {
        app_name: text(&document["app_name"]),
        environment: text(&document["environment"]),
        package_version: text(&document["package_version"]),
        scenarios: document["scenarios"]
            .as_array()
            .expect("scenarios")
            .iter()
            .map(|scenario| Scenario {
                name: text(&scenario["name"]),
                fixture: text(&scenario["fixture"]),
                root: text(&scenario["root"]),
                config: scenario["config"]
                    .as_object()
                    .expect("config")
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect(),
                steps: scenario["steps"]
                    .as_array()
                    .expect("steps")
                    .iter()
                    .map(|step| text(&step[0]))
                    .collect(),
                seed_report: scenario["seed_report"].as_str().map(str::to_owned),
                enabled: scenario["enabled"].as_bool().unwrap_or(true),
            })
            .collect(),
    }
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .expect("a list")
        .iter()
        .map(|item| item.as_str().expect("a string").to_owned())
        .collect()
}

/// The config PHP ran the scenario with, for the library.
pub fn config_for(
    manifest: &Manifest,
    scenario: &Scenario,
    fixtures: &Path,
    report: &Path,
) -> CleverConfig {
    let root = fixtures
        .join(&scenario.fixture)
        .join(&scenario.root)
        .to_string_lossy()
        .into_owned();
    let mut config = CleverConfig::new(&root);

    config.report_path = report.to_string_lossy().into_owned();
    config.app_name.clone_from(&manifest.app_name);
    config.environment.clone_from(&manifest.environment);
    config.package_version.clone_from(&manifest.package_version);

    for (key, value) in &scenario.config {
        match key.as_str() {
            "lonely.min_lines" => config.lonely_min_lines = value.as_u64().expect("int"),
            "lonely.limit" => config.lonely_limit = value.as_u64().expect("int") as usize,
            "churn.limit" => config.churn_limit = value.as_u64().expect("int") as usize,
            "churn.since" => {
                config.churn_since = value
                    .as_str()
                    .filter(|since| !since.is_empty())
                    .map(str::to_owned);
            }
            "welds.max_sites" => config.max_sites = value.as_u64().expect("int") as usize,
            "welds.facades" => config.extra_facades = strings(value),
            "welds.paths" => config.weld_paths = strings(value),
            "owned_diff.paths" => config.owned_paths = strings(value),
            "owned_diff.extensions" => config.owned_extensions = strings(value),
            "exclude" => config.exclude_dirs = strings(value),
            other => panic!("unknown scenario config key {other}"),
        }
    }

    config
}

/// The same config as `molly-core clever` flags.
pub fn flags_for(
    manifest: &Manifest,
    scenario: &Scenario,
    fixtures: &Path,
    report: &Path,
) -> Vec<String> {
    let root = fixtures.join(&scenario.fixture).join(&scenario.root);
    let mut flags = vec![
        "--root".to_owned(),
        root.to_string_lossy().into_owned(),
        "--report".to_owned(),
        report.to_string_lossy().into_owned(),
        "--app-name".to_owned(),
        manifest.app_name.clone(),
        "--environment".to_owned(),
        manifest.environment.clone(),
        "--package-version".to_owned(),
        manifest.package_version.clone(),
    ];
    let mut push = |name: &str, value: String| {
        flags.push(name.to_owned());
        flags.push(value);
    };

    for (key, value) in &scenario.config {
        let number = || value.as_u64().expect("int").to_string();
        let list = |name: &str, push: &mut dyn FnMut(&str, String)| {
            for item in strings(value) {
                push(name, item);
            }
        };
        match key.as_str() {
            "lonely.min_lines" => push("--lonely-min-lines", number()),
            "lonely.limit" => push("--lonely-limit", number()),
            "churn.limit" => push("--churn-limit", number()),
            "churn.since" => push(
                "--churn-since",
                value.as_str().unwrap_or_default().to_owned(),
            ),
            "welds.max_sites" => push("--max-sites", number()),
            "welds.facades" => list("--facade", &mut push),
            "welds.paths" => list("--weld-path", &mut push),
            "owned_diff.paths" => list("--owned-path", &mut push),
            "owned_diff.extensions" => list("--owned-extension", &mut push),
            "exclude" => list("--exclude", &mut push),
            other => panic!("unknown scenario config key {other}"),
        }
    }

    flags
}

pub fn golden_path(scenario: &str, file: &str) -> PathBuf {
    parity_dir().join("goldens").join(scenario).join(file)
}

pub fn golden_text(scenario: &str, file: &str) -> String {
    std::fs::read_to_string(golden_path(scenario, file))
        .unwrap_or_else(|error| panic!("golden {scenario}/{file}: {error}"))
}

pub fn meta(scenario: &str) -> Value {
    read_json(&golden_path(scenario, "meta.json"))
}

/// Replace `generated_at` and every `duration_ms`, the two fields that change on every run, and
/// nothing else. Mirrors `CleverParityHarness::normalize()` in `tests/Feature/CleverParityTest.php`.
pub fn normalize(text: &str) -> String {
    text.split('\n')
        .map(normalize_line)
        .collect::<Vec<_>>()
        .join("\n")
}

fn normalize_line(line: &str) -> String {
    let rest = line.trim_start();
    let indent = &line[..line.len() - rest.len()];

    if let Some(tail) = rest.strip_prefix("\"generated_at\": \"") {
        let comma = if tail.ends_with("\",") { "," } else { "" };
        let value = tail.trim_end_matches(',');
        if value.ends_with('"') && !value[..value.len() - 1].contains('"') {
            return format!("{indent}\"generated_at\": \"{GENERATED_AT}\"{comma}");
        }
    }

    if let Some(tail) = rest.strip_prefix("\"duration_ms\": ") {
        let digits = tail.trim_end_matches(',');
        if !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()) {
            let comma = if tail.ends_with(',') { "," } else { "" };
            return format!("{indent}\"duration_ms\": 0{comma}");
        }
    }

    line.to_owned()
}

/// Every difference between two JSON values, with its path: a different value, a missing or an
/// extra key, a different length, or the same keys in a different order.
pub fn diff_json(expected: &Value, actual: &Value) -> Vec<String> {
    let mut differences = Vec::new();
    walk("$", expected, actual, &mut differences);
    differences
}

fn walk(path: &str, expected: &Value, actual: &Value, out: &mut Vec<String>) {
    match (expected, actual) {
        (Value::Object(left), Value::Object(right)) => {
            let left_keys: Vec<&String> = left.keys().collect();
            let right_keys: Vec<&String> = right.keys().collect();
            if left_keys != right_keys {
                out.push(format!(
                    "{path}: keys php {left_keys:?}, rust {right_keys:?}"
                ));
            }
            for (key, value) in left {
                match right.get(key) {
                    Some(other) => walk(&format!("{path}.{key}"), value, other, out),
                    None => out.push(format!("{path}.{key}: missing in rust")),
                }
            }
        }
        (Value::Array(left), Value::Array(right)) => {
            if left.len() != right.len() {
                out.push(format!(
                    "{path}: php has {} items, rust has {}",
                    left.len(),
                    right.len()
                ));
            }
            for (index, (value, other)) in left.iter().zip(right).enumerate() {
                walk(&format!("{path}[{index}]"), value, other, out);
            }
        }
        _ if expected == actual => {}
        _ => out.push(format!("{path}: php {expected}, rust {actual}")),
    }
}
