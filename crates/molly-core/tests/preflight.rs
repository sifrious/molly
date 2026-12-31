//! What `molly-core run` checks about the machine before the model is asked (MME-9774, MME-9523,
//! MME-9359). A check that fails ends the run with `NOT_RUN` and a code of its own, with no model
//! request. A denied connection is `NOT_RUN` too, and a failed assertion of the candidate is
//! `FAIL`. Each test below runs the real binary with a fake model, offline.

mod support;

use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};

use molly_verify::{git, sha256_hex};
use serde_json::{Value, json};
use support::commits::{commit, edit_task, left_in_temp, of_a_commit};
use support::files::with_own_files;
use support::{FIXED, FakeOllama, Reply, Run, WRONG, fake_ollama, fake_ollama_listing};

/// The exit code, the verdict and the code of the first blocker of each kind of end. No two are
/// the same, so a person and a script can tell them apart without reading the sentences.
const OUTCOMES: [(&str, i32, &str, &str); 9] = [
    ("no vendor/", 3, "NOT_RUN", "vendor_unavailable"),
    (
        "a wrong composer.lock",
        3,
        "NOT_RUN",
        "composer_lock_mismatch",
    ),
    (
        "no composer.lock in the commit",
        3,
        "NOT_RUN",
        "composer_lock_missing",
    ),
    (
        "a linked package that the tests load",
        3,
        "NOT_RUN",
        "linked_package_missing",
    ),
    (
        "a program that is not there",
        3,
        "NOT_RUN",
        "command_missing",
    ),
    (
        "a model that Ollama does not have",
        3,
        "NOT_RUN",
        "model_unavailable",
    ),
    (
        "a connection that the sandbox denies",
        3,
        "NOT_RUN",
        "infrastructure_unavailable",
    ),
    ("an assertion that fails", 1, "FAIL", "command_failed"),
    ("a passing candidate", 0, "PASS", ""),
];

fn outcome(name: &str) -> (i32, &'static str, &'static str) {
    let (_, code, verdict, blocker) = OUTCOMES
        .iter()
        .find(|(known, ..)| *known == name)
        .unwrap_or_else(|| panic!("no outcome {name}"));
    (*code, verdict, blocker)
}

#[test]
fn each_end_has_its_own_verdict_or_code() {
    for (index, (name, _, verdict, code)) in OUTCOMES.iter().enumerate() {
        for (other, _, other_verdict, other_code) in &OUTCOMES[index + 1..] {
            assert_ne!(
                (verdict, code),
                (other_verdict, other_code),
                "{name} and {other}"
            );
        }
    }
}

/// Write files into a directory. A path that ends with `!` is a program.
fn write(root: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let (path, program) = match path.strip_suffix('!') {
            Some(path) => (path, true),
            None => (*path, false),
        };
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
        std::fs::write(&path, text).expect("write");
        if program {
            let mode = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(&path, mode).expect("mode");
        }
    }
}

/// A list of packages as Composer writes it.
fn list(packages: &[Value]) -> String {
    json!({"packages": packages, "dev": true}).to_string()
}

fn package(name: &str, version: &str, autoload: Value) -> Value {
    json!({"name": name, "version": version, "install-path": format!("../{name}"), "autoload": autoload})
}

/// Pint is a small script. It passes when its package is there.
const PINT: &str = "#!/bin/sh\nexec test -f vendor/acme/tool/tool.txt\n";

/// The calculator of the fixture with `vendor/` beside it, and a task that runs Pint on it, without
/// a commit. Each of `linked` is a package of a path repository, a link in `vendor/`.
fn php_run(label: &'static str, model: &FakeOllama, linked: &[Value]) -> (Run, PathBuf) {
    let run = with_own_files(Run::new(label, &model.url));
    let calc = run.task.with_file_name("calc");
    let mut packages = vec![package(
        "acme/tool",
        "1.2.0",
        json!({"psr-4": {"Acme\\Tool\\": "src/"}}),
    )];
    packages.extend(linked.iter().cloned());
    let text = list(&packages);
    write(
        &calc,
        &[
            ("composer.lock", &text),
            ("vendor/composer/installed.json", &text),
            ("vendor/acme/tool/tool.txt", "tool"),
            ("vendor/bin/pint!", PINT),
        ],
    );
    for package in linked {
        let name = package["name"].as_str().expect("a name");
        let short = name.trim_start_matches("acme/");
        write(
            &calc,
            &[(&format!("packages/{short}/src/A.php"), "<?php\n")],
        );
        symlink(
            format!("../../packages/{short}"),
            calc.join("vendor").join(name),
        )
        .expect("link");
    }
    edit_task(&run, |task| {
        let pint =
            json!({"cmd": ["vendor/bin/pint", "--test", "src"], "timeout_s": 60, "kind": "gate"});
        task["verification"]
            .as_array_mut()
            .expect("commands")
            .push(pint);
    });
    (run, calc)
}

/// A JSON file of the evidence of a run.
fn evidence(run: &Run, file: &str) -> Value {
    let path = run.root.join("evidence").join(run.run_id).join(file);
    let text = std::fs::read(&path).unwrap_or_else(|_| panic!("{file}"));
    serde_json::from_slice(&text).expect("json")
}

/// What a run that its preflight stopped says everywhere: the exit code, the summary with the
/// codes, the verdict with its report, the journal, and no request to the model. Gives the first
/// blocker.
fn stopped(name: &str, run: &Run, model: &FakeOllama) -> String {
    let (exit, verdict, code) = outcome(name);
    let (said, summary) = run.once();
    assert_eq!(
        (said, summary["verdict"].as_str()),
        (exit, Some(verdict)),
        "{name}: {summary}"
    );
    assert_eq!(summary["model_requests"], 0, "{name}");
    assert_eq!(summary["preflight"], json!([code]), "{name}: {summary}");
    assert_eq!(
        (model.hits(), model.warmups()),
        (0, 0),
        "{name}: the model was asked"
    );
    let verdict = evidence(run, "verdict.json");
    assert_eq!(
        verdict["preflight"]["failed"],
        json!([code]),
        "{name}: {verdict}"
    );
    let checks: Vec<&str> = verdict["preflight"]["checks"]
        .as_array()
        .expect("checks")
        .iter()
        .filter_map(|check| check["check"].as_str())
        .collect();
    assert_eq!(
        checks,
        [
            "paths",
            "sandbox",
            "toolchain",
            "vendor",
            "vite",
            "database",
            "model"
        ],
        "{name}: every check is named, also the skipped ones"
    );
    let accounting = evidence(run, "accounting.json");
    assert_eq!(accounting["totals"]["model_requests"], 0, "{name}");
    let concluded = run
        .journal()
        .into_iter()
        .find(|entry| entry["command"] == "conclude" && entry["phase"] == "result");
    let concluded = concluded.expect("a conclusion in the journal");
    assert_eq!(concluded["result"]["preflight"], json!([code]), "{name}");
    let blocker = verdict["blockers"][0]
        .as_str()
        .expect("a blocker")
        .to_owned();
    assert!(
        blocker.starts_with(&format!("{code}: ")),
        "{name}: {blocker}"
    );
    blocker
}

#[test]
fn a_php_task_without_vendor_is_not_run_before_the_model_is_asked() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let (run, calc) = php_run("preflight-no-vendor", &model, &[]);
    std::fs::remove_dir_all(calc.join("vendor")).expect("remove vendor");
    let blocker = stopped("no vendor/", &run, &model);
    assert_eq!(
        blocker,
        "vendor_unavailable: repo calc: verification runs vendor/bin/pint, and repo has no vendor/, so no program of Composer is there. Run composer install in repo."
    );
}

#[test]
fn a_wrong_lock_is_not_run_before_the_model_is_asked() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let (run, calc) = php_run("preflight-wrong-lock", &model, &[]);
    write(
        &calc,
        &[(
            "composer.lock",
            &list(&[package("acme/tool", "1.3.0", json!({}))]),
        )],
    );
    let blocker = stopped("a wrong composer.lock", &run, &model);
    assert!(
        blocker.ends_with("vendor/ does not have the packages that composer.lock names: acme/tool is 1.2.0 and not 1.3.0. Run composer install in repo."),
        "{blocker}"
    );
}

/// MME-9774 without a commit: Composer linked the package from a path repository, the copy of the
/// run leaves the link out, and the autoloader of the tests loads it.
#[test]
fn a_linked_package_that_the_tests_load_is_not_run_without_a_revision() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let linked = package(
        "acme/linked",
        "dev-main",
        json!({"psr-4": {"Acme\\Linked\\": "src/"}}),
    );
    let (run, _) = php_run("preflight-linked", &model, &[linked]);
    let blocker = stopped("a linked package that the tests load", &run, &model);
    assert!(
        blocker.starts_with("linked_package_missing: repo calc: verification runs vendor/bin/pint, and acme/linked (vendor/acme/linked: autoload). "),
        "{blocker}"
    );
    assert!(
        blocker.contains("Install with COMPOSER_MIRROR_PATH_REPOS=1 composer install"),
        "{blocker}"
    );
}

/// MME-9774 with a commit: the packages come from the folder, and the same rule holds.
#[test]
fn a_linked_package_that_the_tests_load_is_not_run_with_a_revision() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let (run, repo, _) = of_a_commit("preflight-linked-commit", &model);
    let packages = [
        package("acme/tool", "1.2.0", json!({})),
        json!({"name": "acme/linked", "version": "dev-main", "install-path": "../acme/linked",
               "extra": {"laravel": {"providers": ["Acme\\Linked\\LinkedServiceProvider"]}}}),
    ];
    let text = list(&packages);
    git(&repo, &["checkout", "-q", "--", "src/lib.rs"]).expect("git");
    write(
        &repo,
        &[(".gitignore", "/vendor/\n"), ("composer.lock", &text)],
    );
    let id = commit(&repo);
    write(
        &repo,
        &[
            ("vendor/composer/installed.json", &text),
            ("vendor/acme/tool/tool.txt", "tool"),
            ("vendor/bin/pint!", PINT),
            ("packages/linked/src/A.php", "<?php\n"),
        ],
    );
    symlink("../../packages/linked", repo.join("vendor/acme/linked")).expect("link");
    edit_task(&run, |task| {
        task["revision"] = json!(id);
        let pint =
            json!({"cmd": ["vendor/bin/pint", "--test", "src"], "timeout_s": 60, "kind": "gate"});
        task["verification"]
            .as_array_mut()
            .expect("commands")
            .push(pint);
    });
    let blocker = stopped("a linked package that the tests load", &run, &model);
    assert!(
        blocker.starts_with("linked_package_missing: repo calc: verification runs vendor/bin/pint, and acme/linked (vendor/acme/linked: Laravel provider). "),
        "{blocker}"
    );
    assert!(
        blocker.contains("COMPOSER_MIRROR_PATH_REPOS=1 composer install"),
        "{blocker}"
    );
    assert_eq!(left_in_temp(&run), Vec::<PathBuf>::new());
}

/// A package that nothing loads stays out with a warning, and the run goes on to `PASS`.
#[test]
fn a_linked_package_that_nothing_loads_only_gets_a_warning() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let assets = package("acme/assets", "dev-main", json!({}));
    let (run, _) = php_run("preflight-assets", &model, &[assets]);
    let output = run.command().output().expect("molly-core runs");
    let summary: Value = serde_json::from_slice(&output.stdout).expect("json");
    let (exit, verdict, _) = outcome("a passing candidate");
    assert_eq!(
        (output.status.code(), summary["verdict"].as_str()),
        (Some(exit), Some(verdict)),
        "{summary}"
    );
    assert_eq!(summary.get("preflight"), None);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("repo.warn: left out vendor/acme/assets."),
        "{stderr}"
    );
    let verdict = evidence(&run, "verdict.json");
    assert_eq!(verdict.get("preflight"), None);
    let lines = verdict["uncertainty"].to_string();
    assert!(
        lines.contains("preflight: linked_package_left_out: repo calc: verification runs vendor/bin/pint, and acme/assets (vendor/acme/assets: nothing loads it)."),
        "{lines}"
    );
}

/// A task with `cargo` commands only is never asked about `vendor/`, also when it is broken.
#[test]
fn a_cargo_task_is_not_asked_about_vendor() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = with_own_files(Run::new("preflight-cargo", &model.url));
    let calc = run.task.with_file_name("calc");
    write(&calc, &[("vendor/composer/installed.json", "not a list")]);
    symlink("../../nowhere", calc.join("vendor/linked")).expect("link");
    let (code, summary) = run.once();
    let (exit, verdict, _) = outcome("a passing candidate");
    assert_eq!(
        (code, summary["verdict"].as_str()),
        (exit, Some(verdict)),
        "{summary}"
    );
    let verdict = evidence(&run, "verdict.json");
    assert_eq!(verdict.get("preflight"), None);
    assert!(
        !verdict["uncertainty"].to_string().contains("preflight"),
        "{verdict}"
    );
}

#[test]
fn a_program_that_is_not_there_is_not_run() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = with_own_files(Run::new("preflight-program", &model.url));
    edit_task(&run, |task| {
        let missing = json!({"cmd": ["no-such-test-runner-mme-9774"], "timeout_s": 60});
        task["verification"]
            .as_array_mut()
            .expect("commands")
            .push(missing);
    });
    let blocker = stopped("a program that is not there", &run, &model);
    assert_eq!(
        blocker,
        "command_missing: no-such-test-runner-mme-9774 is not on the PATH that the verifier passes to the commands."
    );
}

/// Ollama lists the models it has. The run asks before its first request, not after.
#[test]
fn a_model_that_ollama_does_not_have_is_not_run_before_the_first_request() {
    let model = fake_ollama_listing(vec![Reply::Answer(FIXED)], Some(&["other:latest"]));
    let run = with_own_files(Run::new("preflight-model", &model.url));
    let blocker = stopped("a model that Ollama does not have", &run, &model);
    assert_eq!(
        blocker,
        "model_unavailable: Ollama at --ollama does not list nemotron-3.5-super:120b-a12b-nvfp4, the model of the workflow. Run ollama pull nemotron-3.5-super:120b-a12b-nvfp4."
    );

    // The same run with the model there passes.
    let model = fake_ollama_listing(
        vec![Reply::Answer(FIXED)],
        Some(&["other:latest", "nemotron-3.5-super:120b-a12b-nvfp4"]),
    );
    let run = with_own_files(Run::new("preflight-model-there", &model.url));
    let (code, summary) = run.once();
    assert_eq!(
        (code, summary["verdict"].as_str()),
        (0, Some("PASS")),
        "{summary}"
    );
    assert_eq!(model.hits(), 1);
}

/// The sandbox of macOS denies every connection, also to this machine. A test that needs a
/// database then says nothing about the candidate, so the verdict is `NOT_RUN` and the model gets
/// no repair request.
#[cfg(target_os = "macos")]
#[test]
fn a_connection_that_the_sandbox_denies_is_not_run_and_not_repaired() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = with_own_files(Run::new("preflight-network", &model.url));
    let calc = run.task.with_file_name("calc");
    let script = "#!/bin/bash\n# A test of a Laravel project connects to PostgreSQL on this machine.\nexec 3<>/dev/tcp/127.0.0.1/5432\n";
    write(&calc, &[("bin/db-test!", script)]);
    edit_task(&run, |task| {
        let test = json!({"cmd": ["bin/db-test"], "timeout_s": 60});
        task["verification"]
            .as_array_mut()
            .expect("commands")
            .push(test);
    });
    let (exit, verdict, code) = outcome("a connection that the sandbox denies");
    let (said, summary) = run.once();
    assert_eq!(
        (said, summary["verdict"].as_str()),
        (exit, Some(verdict)),
        "{summary}"
    );
    assert_eq!(summary["model_requests"], 1, "no repair: {summary}");
    assert_eq!(summary.get("preflight"), None, "the preflight passed");
    assert_eq!(model.hits(), 1);
    let blocker = evidence(&run, "verdict.json")["blockers"][0]
        .as_str()
        .expect("a blocker")
        .to_owned();
    assert!(
        blocker.starts_with(&format!(
            "{code}: bin/db-test could not connect because the macOS sandbox denies the network"
        )),
        "{blocker}"
    );
}

/// The candidate is wrong. That is `FAIL`, and the model gets to repair it.
#[test]
fn an_assertion_that_fails_is_fail() {
    let model = fake_ollama(vec![Reply::Answer(WRONG), Reply::Answer(WRONG)]);
    let run = with_own_files(Run::new("preflight-assertion", &model.url));
    let (exit, verdict, code) = outcome("an assertion that fails");
    let (said, summary) = run.once();
    assert_eq!(
        (said, summary["verdict"].as_str()),
        (exit, Some(verdict)),
        "{summary}"
    );
    assert_eq!(summary["model_requests"], 2, "one repair: {summary}");
    assert_eq!(summary.get("preflight"), None);
    let blocker = evidence(&run, "verdict.json")["blockers"][0]
        .as_str()
        .expect("a blocker")
        .to_owned();
    assert!(
        blocker.starts_with(&format!(
            "{code}: cargo test --offline (exit 101); failing tests: "
        )),
        "{blocker}"
    );
    assert!(blocker.contains("add_returns_the_sum"), "{blocker}");
}

/// The packages of this repository, with the real Pest. The PHP tests of the verifier need them
/// too: run composer install in the root of this repository.
fn packages() -> PathBuf {
    let vendor = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor");
    vendor
        .canonicalize()
        .ok()
        .filter(|vendor| vendor.join("bin/pest").is_file())
        .expect(
            "this test runs Pest from vendor/: run composer install in the root of this repository",
        )
}

const CALC_TEST: &str = "<?php\n\nrequire_once __DIR__.'/../src/Calc.php';\n\nit('adds', fn () => expect(add(2, 3))->toBe(5));\n";
const CALC_WRONG: &str = "<?php\n\nfunction add(int $a, int $b): int\n{\n    return $a - $b;\n}\n";
/// The fix of `CALC_WRONG` as the exact edit that a task asks for by default.
const CALC_RIGHT: &str = "```json\n{\"edits\": [{\"path\": \"src/Calc.php\", \"find\": \"return $a - $b;\", \"replace\": \"return $a + $b;\"}]}\n```\n";
const PHPUNIT_XML: &str = "<phpunit bootstrap=\"vendor/autoload.php\">\n<testsuites><testsuite name=\"all\"><directory>tests</directory></testsuite></testsuites>\n</phpunit>\n";
const PEST_WORKFLOW: &str = "version: 1
name: preflight-pest
runtime: { execution: native-rust, inference: local-only, durable: true }
workspace: { isolation: required, protect_tests: true, freeze_base_revision: true }
retrieval: { strategy: lexical, max_context_tokens: 8192, require_provenance: true }
stages:
  - { id: inspect, uses: graph.retrieve }
  - { id: implement, uses: agent.patch, model: \"qwen2.5-coder:7b\", max_attempts: 2, request_timeout_s: 300 }
  - { id: verify, uses: verification.independent }
  - { id: repair, uses: agent.repair, when: verification.failed, retry_to: verify, max_attempts: 1 }
  - { id: conclude, uses: evidence.finalize, requires: verification.passed }
supervision: { mode: exception_only, report: [blocked, budget_exhausted, completed] }
";

/// A disposable PHP project with the real Pest, as one single dispatch: the original source, and
/// a verification revision that adds the protected Pest test. Its preflight passes, RED proves
/// that the test fails on the original source, and the independent verifier passes the candidate
/// of the fake model (GREEN). The packages are a copy of those of this repository, with the
/// `composer.lock` that installed them, beside the commits as `composer install` leaves them.
#[test]
fn a_real_pest_task_proves_red_and_green_when_the_preflight_passes() {
    let model = fake_ollama_listing(vec![Reply::Answer(CALC_RIGHT)], Some(&["qwen2.5-coder:7b"]));
    let mut run = Run::new("preflight-pest", &model.url);
    let project = run.root.join("php");
    let root = packages();
    let lock = std::fs::read_to_string(root.join("../composer.lock")).expect("the lock");
    write(
        &project,
        &[
            (".gitignore", "/vendor/\n"),
            ("composer.lock", &lock),
            ("phpunit.xml", PHPUNIT_XML),
            ("src/Calc.php", CALC_WRONG),
        ],
    );
    let source = commit(&project);
    write(&project, &[("tests/CalcTest.php", CALC_TEST)]);
    let verification = commit(&project);
    let flags = if cfg!(target_os = "macos") {
        "-cR"
    } else {
        "-R"
    };
    let cloned = std::process::Command::new("cp")
        .arg(flags)
        .arg(&root)
        .arg(project.join("vendor"))
        .status();
    assert!(cloned.is_ok_and(|status| status.success()), "clone vendor/");

    let pinned = sha256_hex(CALC_TEST.as_bytes());
    let task = json!({
        "id": "preflight-pest", "title": "Make add return the sum",
        "description": "add(a, b) in src/Calc.php must return a + b. Change only src/Calc.php.",
        "repo": "php", "revision": verification, "symbols": ["add"],
        "acceptance": ["vendor/bin/pest passes"],
        "authorized_files": ["src/Calc.php"], "protected": ["tests/**", "phpunit.xml"],
        "required_tests": ["tests/CalcTest.php"],
        "verification": [{"cmd": ["vendor/bin/pest", "tests/CalcTest.php"], "timeout_s": 300}],
        "workflow": {
            "id": "wf-preflight-pest-1", "mode": "red-to-green",
            "contract_sha256": "5d1c0ad5a2b8f6e4c3d9e7f1a0b2c4d6e8f0a1b3c5d7e9f1a2b4c6d8e0f2a4b6",
            "source_revision": source,
            "stages": ["red", "freeze", "approve", "implement", "green", "receipt"],
            "approval_boundary": "fixture",
            "protected_tests": [{"path": "tests/CalcTest.php", "sha256": pinned}],
            "red": {"expect": "fail", "required_tests": ["tests/CalcTest.php"]},
        },
    });
    run.task = run.root.join("task.json");
    std::fs::write(&run.task, task.to_string()).expect("task.json");
    run.workflow = run.root.join("workflow.yaml");
    std::fs::write(&run.workflow, PEST_WORKFLOW).expect("workflow.yaml");

    let (code, summary) = run.once();

    assert_eq!(
        (code, summary["verdict"].as_str()),
        (0, Some("PASS")),
        "{summary}"
    );
    assert_eq!(summary["model_requests"], 1);
    assert_eq!(summary.get("preflight"), None);
    assert_eq!(model.hits(), 1);
    let red = evidence(&run, "workflow/red.json");
    assert_eq!(red["outcome"], "RED", "{red}");
    assert_eq!(red["tests"][0]["path"], "tests/CalcTest.php", "{red}");
    assert_eq!(red["tests"][0]["result"], "failed", "{red}");
    assert_eq!(red["tests"][0]["cases"][0]["status"], "failed", "{red}");
    let verdict = evidence(&run, "verdict.json");
    assert_eq!(verdict["outcome"], "PASS", "{verdict}");
    assert_eq!(verdict.get("preflight"), None);
    assert_eq!(evidence(&run, "workflow/receipt.json")["outcome"], "PASS");
    let _ = std::fs::remove_dir_all(&run.root);
}
