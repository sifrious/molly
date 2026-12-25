//! Runs `php artisan`-style commands through Testbench next to the real `molly-core` binary, so a
//! test can compare stdout bytes, exit codes and the last stderr line. When PHP or the Testbench
//! skeleton is missing, `oracle` prints `SKIPPED` and the test passes without comparing.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Mutex;

/// Testbench links its skeleton's `vendor` folder while it boots, so two PHP processes at once
/// can fail. One PHP command runs at a time.
static PHP: Mutex<()> = Mutex::new(());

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

pub fn repo() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

/// The repository, when PHP can run Artisan commands in it.
pub fn oracle(test: &str) -> Option<PathBuf> {
    let repo = repo();
    if !repo.join("vendor/bin/testbench").is_file() {
        eprintln!("SKIPPED {test}: vendor/bin/testbench is missing; run composer install");
        return None;
    }
    match Command::new("php").arg("-v").output() {
        Ok(output) if output.status.success() => Some(repo),
        _ => {
            eprintln!("SKIPPED {test}: php is not on PATH");
            None
        }
    }
}

/// `php -d variables_order=EGPCS vendor/bin/testbench <command> <args>`, with the leaked
/// database variables removed and `envs` set.
pub fn php(repo: &Path, command: &str, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut process = Command::new("php");
    process
        .args([
            "-d",
            "variables_order=EGPCS",
            "vendor/bin/testbench",
            command,
        ])
        .args(args)
        .current_dir(repo);
    for name in LEAKED_ENV {
        process.env_remove(name);
    }
    for (name, value) in envs {
        process.env(name, value);
    }

    let _one_at_a_time = PHP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    process.output().expect("php runs")
}

/// `molly-core <args>` with `envs` set.
pub fn rust(args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut process = Command::new(env!("CARGO_BIN_EXE_molly-core"));
    process.args(args);
    for name in LEAKED_ENV {
        process.env_remove(name);
    }
    for (name, value) in envs {
        process.env(name, value);
    }

    process.output().expect("molly-core runs")
}

/// stdout, the exit code and the last stderr line.
pub fn summary(output: &Output) -> (String, Option<i32>, String) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        output.status.code(),
        stderr.lines().last().unwrap_or_default().to_owned(),
    )
}

/// Both outputs, with `normalize` applied to stdout and the stderr line, must be equal.
pub fn assert_same_with(
    label: &str,
    php: &Output,
    rust: &Output,
    normalize: &dyn Fn(&str) -> String,
) {
    let (php_out, php_code, php_err) = summary(php);
    let (rust_out, rust_code, rust_err) = summary(rust);
    assert_eq!(
        normalize(&rust_out),
        normalize(&php_out),
        "{label}: stdout differs"
    );
    assert_eq!(rust_code, php_code, "{label}: exit code differs");
    assert_eq!(
        normalize(&rust_err),
        normalize(&php_err),
        "{label}: stderr line differs"
    );
}
