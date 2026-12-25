//! The checks of the preflight that need no PHP project: the report, the directories, the
//! sandbox, the programs of the commands and the model.

use std::os::unix::fs::PermissionsExt as _;

use serde_json::json;

use super::*;
use crate::testing::{self, Dir};

/// A task with these commands, each one as its words.
pub(super) fn task(commands: &[&[&str]]) -> Task {
    let verification: Vec<Value> = commands
        .iter()
        .map(|words| json!({"cmd": words, "timeout_s": 60}))
        .collect();
    serde_json::from_value(json!({
        "id": "t", "title": "t", "description": "t", "repo": "calc",
        "symbols": [], "acceptance": [], "authorized_files": ["src/lib.rs"],
        "protected": ["tests/**"], "verification": verification,
    }))
    .expect("a task")
}

/// Write files below `root`, each with its text, and make the ones that end with `!` runnable.
pub(super) fn files(root: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let (path, runnable) = match path.strip_suffix('!') {
            Some(path) => (path, true),
            None => (*path, false),
        };
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
        std::fs::write(&path, text).expect("write");
        if runnable {
            let mode = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(&path, mode).expect("mode");
        }
    }
}

fn finding(code: Code, message: &str) -> Finding {
    Finding {
        code,
        message: message.to_owned(),
    }
}

/// The codes of the failures of a check.
pub(super) fn codes(check: &Check) -> Vec<&'static str> {
    check
        .failures
        .iter()
        .map(|failure| failure.code.as_str())
        .collect()
}

#[test]
fn each_code_has_its_own_name() {
    let all = [
        Code::PathUnwritable,
        Code::SandboxUnavailable,
        Code::ToolchainMissing,
        Code::CommandMissing,
        Code::VendorUnavailable,
        Code::ComposerLockMissing,
        Code::ComposerLockMismatch,
        Code::LinkedPackageMissing,
        Code::LinkedPackageLeftOut,
        Code::MissingViteAssets,
        Code::DatabaseUnsafe,
        Code::DatabaseUnavailable,
        Code::ModelUnavailable,
    ];
    let mut names: Vec<&str> = all.iter().map(|code| code.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), all.len());
}

/// A skipped check never counts as passed, and only a failure stops the run.
#[test]
fn the_report_names_every_check_and_each_failure_once() {
    let mut preflight = Preflight::default();
    preflight.add(Check::skipped("vite", "no Vite"));
    let mut vendor = Check::new("vendor");
    vendor.fail(Code::VendorUnavailable, "no vendor/".to_owned());
    vendor.fail(Code::VendorUnavailable, "still no vendor/".to_owned());
    vendor.warn(Code::LinkedPackageLeftOut, "assets".to_owned());
    preflight.add(vendor);
    let mut paths = Check::new("paths");
    paths.note("all of them".to_owned());
    preflight.add(paths);
    assert!(preflight.failed());
    assert_eq!(
        preflight.blockers(),
        [
            "vendor_unavailable: no vendor/",
            "vendor_unavailable: still no vendor/"
        ]
    );
    assert_eq!(
        preflight.warnings().cloned().collect::<Vec<_>>(),
        [finding(Code::LinkedPackageLeftOut, "assets")]
    );
    assert_eq!(
        preflight.to_json(),
        json!({
            "failed": ["vendor_unavailable"],
            "checks": [
                {"check": "vite", "status": "skipped", "reason": "no Vite"},
                {"check": "vendor", "status": "failed",
                 "failures": [
                    {"code": "vendor_unavailable", "message": "no vendor/"},
                    {"code": "vendor_unavailable", "message": "still no vendor/"},
                 ],
                 "warnings": [{"code": "linked_package_left_out", "message": "assets"}]},
                {"check": "paths", "status": "passed", "note": "all of them"},
            ],
        })
    );

    // A later check of the same name takes the place of the first.
    preflight.add(Check::new("vendor"));
    assert!(!preflight.failed());
    assert_eq!(preflight.checks.len(), 3);
}

#[test]
fn every_directory_of_the_run_takes_a_file_and_keeps_none() {
    let dir = Dir::new("preflight-paths");
    let run = dir.0.join("state/run");
    std::fs::create_dir_all(run.join("work")).expect("mkdir");
    let options = testing::options(&dir.0);

    let check = paths(&options, &run);

    assert_eq!(check.status(), "passed", "{check:?}");
    assert!(options.evidence_root.is_dir(), "the evidence root is made");
    for place in [&run, &run.join("work"), &options.evidence_root] {
        let left: Vec<_> = std::fs::read_dir(place).expect("dir").flatten().collect();
        assert!(
            left.iter().all(|entry| entry.file_name() == "work"),
            "{left:?}"
        );
    }
}

/// Runs in threads of one process share the evidence root, at the same microsecond too.
#[test]
fn probes_of_one_process_at_once_do_not_collide() {
    let dir = Dir::new("preflight-threads");
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..16).map(|_| scope.spawn(|| writable(&dir.0))).collect();
        for handle in handles {
            handle.join().expect("a thread").expect("a probe");
        }
    });
    assert_eq!(std::fs::read_dir(&dir.0).expect("dir").count(), 0);
}

#[test]
fn a_directory_that_takes_no_file_is_named_without_its_path() {
    let dir = Dir::new("preflight-unwritable");
    let run = dir.0.join("run");
    std::fs::create_dir_all(run.join("work")).expect("mkdir");
    let mut options = testing::options(&dir.0);
    // A file where the evidence root should be: nothing can go below it.
    options.evidence_root = dir.0.join("evidence");
    std::fs::write(&options.evidence_root, "a file").expect("write");
    let locked = run.join("work");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500)).expect("mode");

    let check = paths(&options, &run);

    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).expect("mode");
    assert_eq!(codes(&check), ["path_unwritable", "path_unwritable"]);
    let said = check.failures[0].message.clone() + &check.failures[1].message;
    assert!(
        said.contains("the work directory of the run takes no new file ("),
        "{said}"
    );
    assert!(
        said.contains("the evidence root takes no new file ("),
        "{said}"
    );
    assert!(!said.contains(&dir.0.display().to_string()), "{said}");
}

/// The sandbox is never turned off. Without a sandbox the check says why it was skipped.
#[test]
fn the_sandbox_is_there_or_the_check_says_why_not() {
    let check = sandbox();
    if opted_out() || !cfg!(target_os = "macos") {
        assert_eq!(check.status(), "skipped");
        assert!(
            check
                .skipped
                .as_deref()
                .is_some_and(|why| why.contains("isolation: limited"))
        );
    } else {
        assert_eq!(check.status(), "passed", "{check:?}");
        assert!(contained());
    }
}

/// A task with only `cargo` commands is never asked about `vendor/`.
#[test]
fn a_cargo_task_needs_cargo_and_nothing_of_php() {
    let dir = Dir::new("preflight-cargo");
    let trusted = dir.0.join("trusted");
    // A `vendor/` without any list would fail the check `vendor`.
    files(&trusted, &[("vendor/composer/installed.json", "not json")]);
    let task = task(&[
        &["cargo", "test", "--offline"],
        &["cargo", "fmt", "--check"],
    ]);

    let check = toolchain(&task, &trusted, &[]);

    assert_eq!(check.status(), "passed", "{check:?}");
    assert_eq!(check.note, None, "no PHP version was asked");
}

#[test]
fn a_program_that_is_not_there_is_named() {
    let dir = Dir::new("preflight-programs");
    let trusted = dir.0.join("trusted");
    files(
        &trusted,
        &[
            ("bin/test!", "#!/bin/sh\n"),
            ("bin/plain", "#!/bin/sh\n"),
            ("bin/untracked!", "#!/bin/sh\n"),
            ("vendor/bin/pint", "#!/bin/sh\n"),
        ],
    );
    let base = ["bin/test".to_owned(), "bin/plain".to_owned()];
    let task = task(&[
        &["bin/test"],
        &["./bin/test", "--all"],
        &["bin/plain"],
        &["bin/untracked"],
        &["src/lib.rs"],
        &["no-such-program-mme-9774"],
        &["/no/such/program"],
        &["vendor/bin/pint", "--test"],
        &["vendor/bin/pest"],
    ]);

    let check = toolchain(&task, &trusted, &base);

    let said: Vec<String> = check.failures.iter().map(Finding::blocker).collect();
    assert_eq!(
        said,
        [
            "command_missing: bin/plain is not a program of the frozen base. The verifier runs the commands in a checkout of the base, without files that are not committed.",
            "command_missing: bin/untracked is not a program of the frozen base. The verifier runs the commands in a checkout of the base, without files that are not committed.",
            "command_missing: no-such-program-mme-9774 is not on the PATH that the verifier passes to the commands.",
            "command_missing: /no/such/program is not there or cannot run.",
            "command_missing: vendor/bin/pint is not in the copy of vendor/ that the commands use, or it cannot run. Run composer install in repo. A link in vendor/bin/ stays out of the copy.",
            "command_missing: vendor/bin/pest is not in the copy of vendor/ that the commands use, or it cannot run. Run composer install in repo. A link in vendor/bin/ stays out of the copy.",
        ]
    );
}

/// The program of a command from `vendor/bin/` that starts with PHP needs a PHP that is as new
/// as the packages ask for. These tests need `php` in the `PATH`, as the PHP tests of the
/// verifier do.
#[test]
fn a_program_of_composer_needs_php_as_new_as_the_packages_ask() {
    let dir = Dir::new("preflight-php");
    let trusted = dir.0.join("trusted");
    let pest = "#!/usr/bin/env php\n<?php\n";
    files(&trusted, &[("vendor/bin/pest!", pest)]);
    let task = task(&[&["vendor/bin/pest", "tests"]]);

    let check = toolchain(&task, &trusted, &[]);
    assert_eq!(check.status(), "passed", "{check:?}");
    assert!(
        check
            .note
            .as_deref()
            .is_some_and(|note| note.starts_with("PHP "))
    );

    let platform = "<?php\n$issues = array();\n\nif (!(PHP_VERSION_ID >= 990000)) {\n    $issues[] = 'Your Composer dependencies require a PHP version \">= 99.0.0\".';\n}\n";
    files(
        &trusted,
        &[("vendor/composer/platform_check.php", platform)],
    );
    let check = toolchain(&task, &trusted, &[]);
    assert_eq!(codes(&check), ["toolchain_missing"]);
    let said = &check.failures[0].message;
    assert!(said.starts_with("vendor/bin/pest runs with PHP "), "{said}");
    assert!(
        said.ends_with(", and vendor/composer/platform_check.php asks for PHP 99.0.0 or later."),
        "{said}"
    );

    // A shell script needs no PHP.
    files(&trusted, &[("vendor/bin/pest!", "#!/bin/sh\n")]);
    assert_eq!(toolchain(&task, &trusted, &[]).note, None);
}

/// Ollama lists its models at `/api/tags`, with and without the tag `latest`.
#[test]
fn the_model_is_checked_in_the_list_of_ollama() {
    let model_name = "nemotron-3.5-super:120b-a12b-nvfp4";
    let listed = |models: Value| testing::model(200, json!({"models": models})).0;

    let url = listed(json!([{"name": "other:latest"}, {"name": model_name, "model": model_name}]));
    let check = model(&url, model_name);
    assert_eq!(check.status(), "passed", "{check:?}");

    let url = listed(json!([{"name": "llama3:latest", "model": "llama3:latest"}]));
    assert_eq!(model(&url, "llama3").status(), "passed");

    let url = listed(json!([{"name": "other:latest"}]));
    let check = model(&url, model_name);
    assert_eq!(
        check.failures,
        [finding(
            Code::ModelUnavailable,
            &format!(
                "Ollama at --ollama does not list {model_name}, the model of the workflow. Run ollama pull {model_name}."
            )
        )]
    );
}

/// A scripted model answers `/api/generate` only. Nobody knows then, and the check is skipped.
#[test]
fn an_endpoint_without_a_list_skips_the_check() {
    for (status, answer) in [
        (404, json!({"error": "not found"})),
        (200, json!({"response": "x"})),
    ] {
        let (url, _sent) = testing::model(status, answer);
        let check = model(&url, "m");
        assert_eq!(check.status(), "skipped", "{status}: {check:?}");
    }
}

/// Nothing listens there, and the sentence has no address.
#[test]
fn an_endpoint_that_does_not_answer_fails_the_check_without_its_address() {
    let closed =
        std::net::TcpListener::bind("127.0.0.1:0").and_then(|listener| listener.local_addr());
    let url = format!("http://{}", closed.expect("a port"));
    let check = model(&url, "m");
    assert_eq!(codes(&check), ["model_unavailable"]);
    let said = &check.failures[0].message;
    assert!(
        said.starts_with("nothing answers at the address of --ollama ("),
        "{said}"
    );
    assert!(!said.contains("127.0.0.1"), "{said}");
}
