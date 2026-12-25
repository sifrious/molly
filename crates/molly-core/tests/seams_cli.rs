//! `molly-core seams list|show|coverage` against `php artisan molly:seam ... --json` (MME-9512).
//!
//! Every test runs the PHP command through Testbench and the Rust command on the same workspace,
//! then compares stdout byte for byte, the exit code and the stderr line. When PHP or the
//! Testbench skeleton is missing, the test says so and passes without comparing.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

/// Environment variables that would send PHP to somebody else's database.
const LEAKED_ENV: [&str; 14] = [
    "DB_CONNECTION",
    "DB_DATABASE",
    "DB_HOST",
    "DB_PASSWORD",
    "DB_PORT",
    "DB_USERNAME",
    "DB_URL",
    "SLACK_DB_CONNECTION",
    "SLACK_DB_DATABASE",
    "SLACK_DB_HOST",
    "SLACK_DB_PASSWORD",
    "SLACK_DB_PORT",
    "SLACK_DB_USERNAME",
    "SLACK_DB_URL",
];

fn repo() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

/// The repository, when PHP can run `molly:seam` in it.
fn oracle() -> Option<PathBuf> {
    let repo = repo();
    if !repo.join("vendor/bin/testbench").is_file() {
        eprintln!("SKIPPED seams_cli: vendor/bin/testbench is missing; run composer install");
        return None;
    }
    match Command::new("php").arg("-v").output() {
        Ok(output) if output.status.success() => Some(repo),
        _ => {
            eprintln!("SKIPPED seams_cli: php is not on PATH");
            None
        }
    }
}

fn php(repo: &Path, args: &[&str]) -> Output {
    let mut command = Command::new("php");
    command
        .args([
            "-d",
            "variables_order=EGPCS",
            "vendor/bin/testbench",
            "molly:seam",
        ])
        .args(args)
        .current_dir(repo);
    for name in LEAKED_ENV {
        command.env_remove(name);
    }
    command.output().expect("php runs")
}

fn rust(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .arg("seams")
        .args(args)
        .output()
        .expect("molly-core runs")
}

/// stdout, the exit code and the last stderr line.
fn summary(output: &Output) -> (String, Option<i32>, String) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        output.status.code(),
        stderr.lines().last().unwrap_or_default().to_owned(),
    )
}

fn assert_same(label: &str, php: &Output, rust: &Output) {
    let (php_out, php_code, php_err) = summary(php);
    let (rust_out, rust_code, rust_err) = summary(rust);
    assert_eq!(rust_out, php_out, "{label}: stdout differs");
    assert_eq!(rust_code, php_code, "{label}: exit code differs");
    assert_eq!(rust_err, php_err, "{label}: stderr line differs");
}

fn catalogue_ids(repo: &Path) -> Vec<String> {
    let text =
        std::fs::read_to_string(repo.join("resources/seams/catalogue.json")).expect("catalogue");
    let catalogue: Value = serde_json::from_str(&text).expect("catalogue JSON");

    catalogue["seams"]
        .as_array()
        .expect("seams")
        .iter()
        .map(|seam| seam["source_guide_id"].as_str().expect("id").to_owned())
        .collect()
}

fn workspace(repo: &Path) -> String {
    // The repository has a composer.lock, so each pack reads as supported.
    repo.to_string_lossy().into_owned()
}

#[test]
fn list_matches_php() {
    let Some(repo) = oracle() else { return };
    let workspace = workspace(&repo);
    assert_same(
        "list",
        &php(
            &repo,
            &["list", &format!("--workspace={workspace}"), "--json"],
        ),
        &rust(&["list", "--workspace", &workspace, "--json"]),
    );
}

#[test]
fn list_without_a_lock_reports_each_pack_as_unavailable_like_php() {
    let Some(repo) = oracle() else { return };
    let empty = std::env::temp_dir().join(format!("molly-seams-nolock-{}", std::process::id()));
    std::fs::create_dir_all(&empty).expect("mkdir");
    let empty = empty
        .canonicalize()
        .expect("real path")
        .to_string_lossy()
        .into_owned();
    assert_same(
        "list without composer.lock",
        &php(&repo, &["list", &format!("--workspace={empty}"), "--json"]),
        &rust(&["list", "--workspace", &empty, "--json"]),
    );
    let _ = std::fs::remove_dir_all(&empty);
}

#[test]
fn show_matches_inspect_for_every_executable_pack() {
    let Some(repo) = oracle() else { return };
    let workspace = workspace(&repo);
    for id in [
        "laravel-framework/commands",
        "laravel-framework/controllers",
    ] {
        let expected = php(
            &repo,
            &[
                "inspect",
                &format!("--workspace={workspace}"),
                &format!("--seam={id}"),
                "--json",
            ],
        );
        assert_same(
            &format!("show {id}"),
            &expected,
            &rust(&["show", id, "--workspace", &workspace, "--json"]),
        );
        assert_same(
            &format!("show --seam {id}"),
            &expected,
            &rust(&[
                "show",
                &format!("--seam={id}"),
                "--workspace",
                &workspace,
                "--json",
            ]),
        );
    }
}

#[test]
fn coverage_matches_php_unfiltered_and_by_family() {
    let Some(repo) = oracle() else { return };
    assert_same(
        "coverage",
        &php(&repo, &["coverage", "--json"]),
        &rust(&["coverage", "--json"]),
    );
    let coverage: Value =
        serde_json::from_slice(&php(&repo, &["coverage", "--json"]).stdout).expect("JSON");
    let families: Vec<String> = coverage["families"]
        .as_array()
        .expect("families")
        .iter()
        .map(|family| family["id"].as_str().expect("id").to_owned())
        .collect();
    assert!(
        !families.is_empty(),
        "coverage.json defines behavior families"
    );
    for family in families {
        assert_same(
            &format!("coverage --family={family}"),
            &php(
                &repo,
                &["coverage", &format!("--family={family}"), "--json"],
            ),
            &rust(&["coverage", &format!("--family={family}"), "--json"]),
        );
    }
}

/// All 155 catalogue entries through `coverage --seam` and through `show`, in parallel chunks.
#[test]
fn every_catalogue_entry_matches_php() {
    let Some(repo) = oracle() else { return };
    let ids = catalogue_ids(&repo);
    assert_eq!(ids.len(), 155, "the catalogue has 155 seam types");
    std::thread::scope(|scope| {
        for chunk in ids.chunks(ids.len().div_ceil(8)) {
            let repo = &repo;
            scope.spawn(move || {
                for id in chunk {
                    let expected = php(repo, &["coverage", &format!("--seam={id}"), "--json"]);
                    assert_same(
                        &format!("coverage --seam={id}"),
                        &expected,
                        &rust(&["coverage", &format!("--seam={id}"), "--json"]),
                    );
                    assert_same(
                        &format!("show {id}"),
                        &expected,
                        &rust(&["show", id, "--json"]),
                    );
                }
            });
        }
    });
}

#[test]
fn failures_match_php() {
    let Some(repo) = oracle() else { return };
    let workspace = workspace(&repo);
    let missing = format!(
        "--workspace={}/does-not-exist",
        std::env::temp_dir().display()
    );
    let cases: [(&[&str], &[&str]); 5] = [
        (
            &["coverage", "--seam=MME-0", "--json"],
            &["coverage", "--seam=MME-0", "--json"],
        ),
        (
            &["coverage", "--family=nope", "--json"],
            &["coverage", "--family=nope", "--json"],
        ),
        (
            &["coverage", "--seam=MME-6421", "--family=nope", "--json"],
            &["coverage", "--seam=MME-6421", "--family=nope", "--json"],
        ),
        (
            &["inspect", "--seam=Not/Valid", "--json"],
            &["show", "Not/Valid", "--json"],
        ),
        (
            &["inspect", "--seam=laravel-framework/missing", "--json"],
            &["show", "laravel-framework/missing", "--json"],
        ),
    ];
    for (php_args, rust_args) in cases {
        let mut php_args = php_args.to_vec();
        let mut rust_args = rust_args.to_vec();
        let flag = format!("--workspace={workspace}");
        if php_args[0] == "inspect" {
            php_args.push(&flag);
            rust_args.push(&flag);
        }
        assert_same(
            &format!("{php_args:?}"),
            &php(&repo, &php_args),
            &rust(&rust_args),
        );
    }
    assert_same(
        "list in a missing workspace",
        &php(&repo, &["list", &missing, "--json"]),
        &rust(&["list", &missing, "--json"]),
    );
}

#[test]
fn usage_errors_exit_2() {
    for args in [
        vec!["list"],
        vec!["list", "--bogus", "--json"],
        vec!["coverage", "--seam"],
        vec!["show", "--json"],
        vec!["nope", "--json"],
    ] {
        let output = rust(&args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?} printed to stdout");
    }
}
