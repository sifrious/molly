//! `molly-core verify` and `molly-core run` against Gage's environment and endpoint
//! repros on molly#171 (comment 7467357440).

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use molly_run::materialize;
use molly_verify::{git, scratch_dir};

const TOKEN: &str = "syn-secret-value-7f3a9c2e5b81";

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures/m1")
}

/// `molly-core` with a Molly home that does not exist: no settings of the account are read, no
/// task is bound, and a refused run writes nothing at all.
fn molly_core() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_molly-core"));
    command.env("MOLLY_HOME", scratch_dir("verify-molly-home"));
    command
}

fn candidate(trusted: &Path, base: &str, work: &Path, body: &str) -> Vec<u8> {
    git(
        trusted,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            &work.to_string_lossy(),
            base,
        ],
    )
    .expect("worktree");
    let path = work.join("src/lib.rs");
    let source = std::fs::read_to_string(&path).expect("lib.rs");
    let fixed = source.replacen(
        "pub fn add(a: i64, b: i64) -> i64 {\n    a - b\n}",
        &format!("pub fn add(a: i64, b: i64) -> i64 {{\n    {body}\n}}"),
        1,
    );
    assert_ne!(source, fixed, "the fixture changed shape");
    std::fs::write(path, fixed).expect("write");
    let diff = git(work, &["diff", base]).expect("diff");
    git(
        trusted,
        &["worktree", "remove", "--force", &work.to_string_lossy()],
    )
    .expect("remove");

    diff.into_bytes()
}

/// What `verify` says about `candidate.diff` in `root`.
fn verdict(root: &Path, trusted: &Path, base: &str) -> serde_json::Value {
    let output = molly_core()
        .args(["verify", "--repo"])
        .arg(trusted)
        .args(["--base", base, "--candidate-base", base, "--task"])
        .arg(fixture().join("task.json"))
        .arg("--diff")
        .arg(root.join("candidate.diff"))
        .arg("--out")
        .arg(root.join("out"))
        .output()
        .expect("molly-core verify");
    serde_json::from_slice(&output.stdout).expect("verdict")
}

#[test]
fn the_child_environment_is_cleared_and_output_is_redacted() {
    let root = scratch_dir("verify-env");
    let trusted = root.join("trusted");
    let base = materialize(&fixture().join("calc"), &trusted).expect("fixture");
    let body = format!(
        "{{\n        use std::io::Write as _;\n        let seen = std::env::var(\"MOLLY_SYN_TOKEN\").unwrap_or_default();\n        let _ = std::io::stdout().write_all(format!(\"ENV[{{seen}}] LIT[{TOKEN}]\\n\").as_bytes());\n    }}\n    a + b"
    );
    let diff = candidate(&trusted, &base, &root.join("cand"), &body);
    std::fs::write(root.join("candidate.diff"), &diff).expect("diff");
    let out = root.join("out");

    let output = molly_core()
        .args(["verify", "--repo"])
        .arg(&trusted)
        .args(["--base", &base, "--candidate-base", &base, "--task"])
        .arg(fixture().join("task.json"))
        .arg("--diff")
        .arg(root.join("candidate.diff"))
        .arg("--out")
        .arg(&out)
        .env("MOLLY_SYN_TOKEN", TOKEN)
        .output()
        .expect("molly-core verify");
    let verdict = std::fs::read_to_string(out.join("verdict.json")).expect("verdict");
    let _ = std::fs::remove_dir_all(&root);

    // The candidate writes to stdout past the test program's capture, which could forge its
    // result lines, so the PASS goes to a person (`output_forgery`); the commands still ran.
    assert_eq!(output.status.code(), Some(3), "{verdict}");
    let document: serde_json::Value = serde_json::from_str(&verdict).expect("json");
    assert_eq!(document["outcome"], "REVIEW_REQUIRED", "{verdict}");
    assert_eq!(
        document["blockers"],
        serde_json::json!([
            "output_forgery_suspect: src/lib.rs: stdout (writes to standard output directly)"
        ]),
        "{verdict}"
    );
    assert!(
        !verdict.contains(TOKEN),
        "the token reached the evidence: {verdict}"
    );
    assert!(
        verdict.contains("ENV[]"),
        "the child saw the parent's variable: {verdict}"
    );
    assert!(verdict.contains("[redacted:MOLLY_SYN_TOKEN]"), "{verdict}");
    assert!(!verdict.contains("/var/folders"), "{verdict}");
}

#[test]
fn run_refuses_a_non_loopback_model_endpoint_before_doing_anything() {
    let evidence = scratch_dir("run-nonlocal");
    let output = molly_core()
        .args(["run", "--task"])
        .arg(fixture().join("task.json"))
        .arg("--workflow")
        .arg(fixture().join("workflow.yaml"))
        .arg("--evidence")
        .arg(&evidence)
        .args(["--ollama", "http://gage-nonlocal.invalid:11434"])
        .output()
        .expect("molly-core run");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(!output.status.success());
    assert!(
        stderr.contains("local_only") || stdout.contains("local_only"),
        "{stdout}{stderr}"
    );
    assert!(
        !evidence.exists(),
        "nothing may be written for a refused endpoint"
    );
}

#[test]
fn a_refused_model_endpoint_is_not_repeated_on_the_terminal() {
    for url in [
        "http://somebody:swordfish@models.example:11434",
        "http://somebody:swordfish@[models.example",
        "http://models.example:11434/?token=swordfish",
    ] {
        let root = scratch_dir("run-refused");
        let output = molly_core()
            .args(["run", "--ollama", url, "--task"])
            .arg(fixture().join("task.json"))
            .arg("--workflow")
            .arg(fixture().join("workflow.yaml"))
            .arg("--evidence")
            .arg(root.join("evidence"))
            .arg("--state")
            .arg(root.join("state"))
            .output()
            .expect("molly-core run");
        let printed = [output.stdout, output.stderr].concat();
        let printed = String::from_utf8_lossy(&printed);

        assert!(!output.status.success());
        assert!(!root.exists(), "nothing may be written");
        assert!(printed.contains("--ollama"), "{printed}");
        for part in ["somebody", "swordfish", "models.example"] {
            assert!(!printed.contains(part), "{printed}");
        }
    }
}

/// `verify` checks out the base in the repository it is given. A hook there is the code of
/// somebody, and it would run outside the sandbox.
#[test]
fn no_hook_of_the_repository_runs_during_a_verification() {
    let root = scratch_dir("verify-hook");
    let trusted = root.join("trusted");
    let base = materialize(&fixture().join("calc"), &trusted).expect("fixture");
    let diff = candidate(&trusted, &base, &root.join("cand"), "a + b");
    std::fs::write(root.join("candidate.diff"), &diff).expect("diff");
    let ran = root.join("ran");
    for hooks in [".git/hooks", ".githooks"] {
        let hook = trusted.join(hooks).join("post-checkout");
        std::fs::create_dir_all(trusted.join(hooks)).expect("mkdir");
        let script = format!("#!/bin/sh\necho {hooks} >> '{}'\nexit 1\n", ran.display());
        std::fs::write(&hook, script).expect("hook");
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).expect("mode");
        let path = trusted.join(hooks).display().to_string();
        git(&trusted, &["config", "core.hooksPath", &path]).expect("setting");

        let verdict = verdict(&root, &trusted, &base);
        assert!(!ran.exists(), "{hooks}: the hook ran, {verdict}");
        assert_eq!(verdict["outcome"], "PASS", "{hooks}: {verdict}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// `git replace` puts another object in the place of one. A base with a weaker test in it would
/// let a wrong patch pass.
#[test]
fn a_replacement_in_the_repository_changes_no_verdict() {
    for replaced in ["{}", "{}^{tree}", "{}:tests/arith.rs"] {
        let root = scratch_dir("verify-replace");
        let trusted = root.join("trusted");
        let base = materialize(&fixture().join("calc"), &trusted).expect("fixture");
        let patches = [("a * b", "FAIL"), ("a + b", "PASS")].map(|(body, outcome)| {
            let diff = candidate(&trusted, &base, &root.join("cand"), body);
            (diff, outcome)
        });

        let run = |step: &[&str]| git(&trusted, step).expect("git").trim().to_owned();
        let test = trusted.join("tests/arith.rs");
        let source = std::fs::read_to_string(&test).expect("arith.rs");
        let weaker = source.replace("assert_eq!(add(", "let _ = (add(");
        assert_ne!(source, weaker, "the fixture changed shape");
        std::fs::write(&test, weaker).expect("write");
        let person = ["-c", "user.name=x", "-c", "user.email=x@localhost"];
        run(&[&person[..], &["commit", "-qam", "weaker"]].concat());
        let weaker = run(&["rev-parse", "HEAD"]);
        run(&["reset", "-q", "--hard", &base]);
        let object = |commit: &str| run(&["rev-parse", &replaced.replace("{}", commit)]);
        run(&["replace", &object(&base), &object(&weaker)]);

        for (diff, outcome) in patches {
            std::fs::write(root.join("candidate.diff"), diff).expect("diff");
            let verdict = verdict(&root, &trusted, &base);
            assert_eq!(verdict["outcome"], outcome, "{replaced}: {verdict}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
