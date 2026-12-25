//! The Rust Clever library against the reports PHP's `clever:*` commands wrote.
//!
//! Every scenario in `resources/parity/clever/scenarios.json` runs on the fixture repositories,
//! and each report the Rust code writes is compared with the PHP golden byte for byte after
//! `generated_at` and `duration_ms` are normalized, then field by field with the path of each
//! difference. See `tests/support/clever_parity.rs`.

mod support;

use molly_complexity::{Clever, ProbeKind, build_metric_rows};
use molly_phpjson::{Key, Value, decode};
use serde_json::json;
use sha2::{Digest, Sha256};
use support::clever_parity as parity;

/// The metric rows of every probe in a report, as the golden's `metric_rows` records them.
fn metric_rows(report: &str) -> serde_json::Value {
    let Ok(Value::Array(document)) = decode(report, 512) else {
        return serde_json::Value::Null;
    };
    let Some(Value::Array(probes)) = document.get(&Key::Str("probes".to_owned())) else {
        return serde_json::Value::Null;
    };

    let mut rows = serde_json::Map::new();
    for (key, probe) in probes.iter() {
        let Value::Array(probe) = probe else { continue };
        let Some(Value::Array(metrics)) = probe.get(&Key::Str("metrics".to_owned())) else {
            continue;
        };
        let list: Vec<serde_json::Value> = build_metric_rows(metrics)
            .into_iter()
            .map(|row| json!({"label": row.label, "value": row.value, "indent": row.indent}))
            .collect();
        rows.insert(key.to_text(), serde_json::Value::Array(list));
    }

    // PHP's empty `$rows = []` is a JSON list, not an object.
    if rows.is_empty() {
        return json!([]);
    }

    serde_json::Value::Object(rows)
}

fn kind_of(command: &str) -> Option<ProbeKind> {
    ProbeKind::from_command(command)
}

#[test]
fn goldens_were_made_from_the_current_php_sources() {
    let root = parity::repo_root();
    let mut paths = Vec::new();
    let mut pending = vec![root.join("src/Complexity")];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory)
            .expect("read src/Complexity")
            .flatten()
        {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                paths.push(path);
            }
        }
    }
    paths.push(root.join("config/molly-complexity.php"));
    paths.push(root.join("src/Workspace/Directory.php"));

    let mut lines: Vec<(String, String)> = paths
        .iter()
        .map(|path| {
            let relative = path
                .strip_prefix(&root)
                .expect("under the root")
                .to_string_lossy()
                .into_owned();
            let digest = format!(
                "{:x}",
                Sha256::digest(std::fs::read(path).expect("read a PHP file"))
            );
            (relative, digest)
        })
        .collect();
    lines.sort();
    let listing: String = lines
        .iter()
        .map(|(path, digest)| format!("{digest}  {path}\n"))
        .collect();
    let digest = format!("{:x}", Sha256::digest(listing.as_bytes()));
    let stored = parity::read_json(&parity::parity_dir().join("goldens/manifest.json"));

    assert_eq!(
        stored["source_sha256"].as_str(),
        Some(digest.as_str()),
        "A PHP Clever source changed. Run: CLEVER_PARITY_WRITE=1 vendor/bin/pest tests/Feature/CleverParityTest.php"
    );
}

#[test]
fn every_golden_scenario_is_in_the_manifest() {
    let manifest = parity::manifest();
    let stored = parity::read_json(&parity::parity_dir().join("goldens/manifest.json"));
    let recorded: Vec<&str> = stored["scenarios"]
        .as_array()
        .expect("scenarios")
        .iter()
        .filter_map(|name| name.as_str())
        .collect();
    let current: Vec<&str> = manifest
        .scenarios
        .iter()
        .map(|scenario| scenario.name.as_str())
        .collect();

    assert_eq!(recorded, current);
    assert!(current.len() >= 30, "the scenario list lost cases");
}

#[test]
fn every_scenario_matches_php() {
    let manifest = parity::manifest();
    let temp = parity::TempDir::new("library");
    parity::build_fixtures(&temp.0);
    let fixtures = temp.0.join("fixtures");
    let mut failures: Vec<String> = Vec::new();
    let mut compared = 0usize;
    let mut expected_reports = 0usize;

    for scenario in manifest
        .scenarios
        .iter()
        .filter(|scenario| scenario.enabled)
    {
        let report = temp.0.join(format!("{}.json", scenario.name));
        let config = parity::config_for(&manifest, scenario, &fixtures, &report);
        if let Some(seed) = &scenario.seed_report {
            std::fs::write(&report, seed).expect("seed the report");
        }
        let expected_meta = parity::meta(&scenario.name);
        expected_reports += expected_meta["steps"].as_array().map_or(0, |steps| {
            steps
                .iter()
                .filter(|step| step["report"].is_string())
                .count()
        });
        let clever = Clever::new(&config);

        for (index, command) in scenario.steps.iter().enumerate() {
            let step = &expected_meta["steps"][index];
            let label = format!("{}/{:02}-{command}", scenario.name, index + 1);

            let outcome = match kind_of(command) {
                Some(kind) => clever.scan_one(kind).map(|(result, _)| vec![result]),
                None => clever.scan(),
            };
            let exit_code = match &outcome {
                Ok(results) => i64::from(
                    results
                        .iter()
                        .any(|result| result.status == molly_complexity::ProbeStatus::Error),
                ),
                Err(_) => -1,
            };
            if exit_code != step["exit_code"].as_i64().unwrap_or(-2) {
                failures.push(format!(
                    "{label}: exit code php {}, rust {exit_code}",
                    step["exit_code"]
                ));
            }

            let Some(golden_name) = step["report"].as_str() else {
                continue;
            };
            let Ok(text) = std::fs::read_to_string(&report) else {
                failures.push(format!("{label}: rust wrote no report"));
                continue;
            };
            let actual = parity::normalize(&text);
            let golden = parity::golden_text(&scenario.name, golden_name);
            compared += 1;

            let differences = match (serde_json::from_str(&golden), serde_json::from_str(&actual)) {
                (Ok(php), Ok(rust)) => parity::diff_json(&php, &rust),
                _ => vec!["a report is not valid JSON".to_owned()],
            };
            for difference in differences.iter().take(5) {
                failures.push(format!("{label}: {difference}"));
            }
            if differences.is_empty() && actual != golden {
                failures.push(format!("{label}: same fields, different bytes"));
            }
            if metric_rows(&actual) != step["metric_rows"] {
                failures.push(format!("{label}: metric rows differ"));
            }
        }
    }

    assert!(expected_reports >= 40, "the goldens lost reports");
    assert_eq!(
        compared, expected_reports,
        "every golden report is compared"
    );
    assert!(
        failures.is_empty(),
        "{} differences:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// PHP's `json_encode` throws on a path that is not UTF-8, so the whole command fails and the
/// existing report stays as it was. APFS refuses such a file name, so this runs where the file
/// system accepts one, such as Linux.
#[test]
#[cfg(unix)]
fn a_measured_path_that_is_not_utf8_stops_the_command() {
    use std::os::unix::ffi::OsStrExt;

    let temp = parity::TempDir::new("non-utf8");
    let app = temp.0.join("app");
    std::fs::create_dir_all(&app).expect("create app/");
    let name = std::ffi::OsStr::from_bytes(b"caf\xE9.php");

    if std::fs::write(app.join(name), "<?php\n$a = new Thing(1);\n").is_err() {
        return;
    }

    let report = temp.0.join("report.json");
    let mut config = molly_complexity::CleverConfig::new(&temp.0.to_string_lossy());
    config.report_path = report.to_string_lossy().into_owned();

    let outcome = Clever::new(&config).scan_one(ProbeKind::WeldedCallSites);

    assert_eq!(
        outcome.err(),
        Some(molly_complexity::ReportError::MalformedUtf8)
    );
    assert!(!report.exists());
}
