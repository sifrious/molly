//! `molly-core clever` against what PHP's `clever:*` commands printed and wrote.
//!
//! The binary runs every scenario in `resources/parity/clever/scenarios.json` on the fixture
//! repositories. Its stdout and its report must equal PHP's byte for byte once `generated_at` and
//! `duration_ms` are normalized, and its exit code must equal PHP's. The scenarios with Clever
//! disabled check that nothing is measured or written without `--enable`.

#[path = "../../molly-complexity/tests/support/clever_parity.rs"]
mod parity;

use std::path::Path;
use std::process::{Command, Output};

fn molly_core(arguments: &[String], seed: Option<&Path>) -> Output {
    let _ = seed;
    Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .args(arguments)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("run molly-core")
}

fn run_scenarios() -> Vec<String> {
    let manifest = parity::manifest();
    let temp = parity::TempDir::new("cli");
    parity::build_fixtures(&temp.0);
    let fixtures = temp.0.join("fixtures");
    let mut failures = Vec::new();
    let mut compared = 0usize;
    let mut expected_files = 0usize;

    for scenario in &manifest.scenarios {
        let report = temp.0.join(format!("{}.json", scenario.name));
        if let Some(seed) = &scenario.seed_report {
            std::fs::write(&report, seed).expect("seed the report");
        }
        let expected_meta = parity::meta(&scenario.name);

        for (index, command) in scenario.steps.iter().enumerate() {
            let step = &expected_meta["steps"][index];
            let label = format!("{}/{:02}-{command}", scenario.name, index + 1);
            let mut arguments = vec!["clever".to_owned(), command.clone(), "--json".to_owned()];
            if scenario.enabled {
                arguments.push("--enable".to_owned());
            }
            arguments.extend(parity::flags_for(&manifest, scenario, &fixtures, &report));
            let output = molly_core(&arguments, None);

            let code = i64::from(output.status.code().unwrap_or(-1));
            if code != step["exit_code"].as_i64().unwrap_or(-2) {
                failures.push(format!(
                    "{label}: exit code php {}, rust {code}",
                    step["exit_code"]
                ));
            }

            if let Some(name) = step["stdout"].as_str() {
                expected_files += 1;
                compared += 1;
                let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
                let actual = parity::normalize(&stdout);
                let golden = parity::golden_text(&scenario.name, name);
                if actual != golden {
                    let differences =
                        match (serde_json::from_str(&golden), serde_json::from_str(&actual)) {
                            (Ok(php), Ok(rust)) => parity::diff_json(&php, &rust),
                            _ => vec!["stdout is not valid JSON".to_owned()],
                        };
                    failures.push(format!("{label} stdout: {}", differences.join("; ")));
                }
            } else if scenario.enabled {
                failures.push(format!("{label}: the golden has no stdout"));
            } else if !output.stdout.is_empty() || report.exists() {
                failures.push(format!(
                    "{label}: a disabled command printed or wrote something"
                ));
            } else if !String::from_utf8_lossy(&output.stderr)
                .contains("Clever measurements are disabled.")
            {
                failures.push(format!("{label}: the disabled message is missing"));
            }

            if let Some(name) = step["report"].as_str() {
                expected_files += 1;
                compared += 1;
                let actual = std::fs::read_to_string(&report).map(|text| parity::normalize(&text));
                if actual.as_deref().ok()
                    != Some(parity::golden_text(&scenario.name, name).as_str())
                {
                    failures.push(format!("{label}: the report differs from the golden"));
                }
            }
        }
    }

    assert_eq!(compared, expected_files);
    assert!(compared >= 80, "compared only {compared} files");

    failures
}

#[test]
fn stdout_reports_and_exit_codes_match_php() {
    let failures = run_scenarios();

    assert!(
        failures.is_empty(),
        "{} differences:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn a_command_without_enable_measures_nothing() {
    let temp = parity::TempDir::new("disabled");
    let report = temp.0.join("report.json");
    let arguments: Vec<String> = [
        "clever",
        "scan",
        "--json",
        "--root",
        &temp.0.to_string_lossy(),
        "--report",
        &report.to_string_lossy(),
    ]
    .iter()
    .map(|argument| (*argument).to_owned())
    .collect();
    let output = molly_core(&arguments, None);

    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Clever measurements are disabled."));
    assert!(!report.exists());
}

#[test]
fn unknown_flags_are_usage_errors() {
    let arguments: Vec<String> = ["clever", "scan", "--enable", "--score"]
        .iter()
        .map(|argument| (*argument).to_owned())
        .collect();
    let output = molly_core(&arguments, None);

    assert_eq!(output.status.code(), Some(2));
}
