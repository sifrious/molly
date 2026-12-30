//! RED: the commands of a task on the unpatched base, before any code changes (MME-9517).
//!
//! A task that changes behaviour has to show first that its protected tests fail on the frozen
//! base. The verifier copies the base into a repository of its own, checks it out, and runs the
//! commands of the task there in the same sandbox, and reads their output the same way, as for a
//! candidate. Nothing is applied.
//!
//! A RED counts only when the base builds and at least one protected test is reported as
//! `FAILED`. A base whose tests pass, a base that does not build, a failure of tests that are not
//! protected, a command that timed out or left the sandbox, and a run that never happened are all
//! refused: none of them says that the task asks for missing behaviour.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::{Value, json};

use crate::checkout::Checkout;
use crate::command::Scrubber;
use crate::contain::{Containment, Isolation};
use crate::finding::failing_tests;
use crate::hints::test_names;
use crate::protected::{Sources, digests, protected_files, rust_sources};
use crate::runner::is_cargo_test;
use crate::{
    Base, Outcome, Request, Run, Task, ToolSettings, Verdict, checked_tools, commands,
    verification_problems,
};

/// What the verifier is asked to check before any code changes: the base itself.
#[derive(Debug, Clone)]
pub struct BaseRequest<'a> {
    /// The repository that has the base revision and `vendor/`. The verifier writes nothing there.
    pub repo: &'a Path,
    /// The base revision frozen when the task started.
    pub frozen_base: &'a str,
    pub task: &'a Task,
    /// A directory the verifier owns for its workspace. It must not exist yet.
    pub scratch: &'a Path,
    /// The tool directories a person allowed in Molly's settings, as for a candidate.
    pub tools: &'a ToolSettings,
}

/// Why a RED counts or is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedReason {
    /// The base builds and at least one protected test failed.
    Meaningful,
    /// Every command passed on the base, so there is nothing to implement.
    BasePasses,
    /// The commands exited 0 on the base, and nobody confirmed the tests.
    Unconfirmed,
    /// A test command failed and no test was reported as failed: the base does not build.
    BuildFailed,
    /// Tests failed, and none of them is in a protected file.
    NoProtectedTestFailed,
    /// A command timed out, hit a limit, left the sandbox or changed a protected file.
    Unreliable,
    /// No command could run, so the base says nothing.
    NotRun,
}

impl RedReason {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            RedReason::Meaningful => "meaningful_red",
            RedReason::BasePasses => "red_base_passes",
            RedReason::Unconfirmed => "red_unconfirmed",
            RedReason::BuildFailed => "red_build_failed",
            RedReason::NoProtectedTestFailed => "red_no_protected_test_failed",
            RedReason::Unreliable => "red_unreliable",
            RedReason::NotRun => "red_not_run",
        }
    }

    /// The process exit code of `molly-core red`: 0 for a meaningful RED, 3 when nothing ran,
    /// and 1 for every other refusal.
    #[must_use]
    pub fn exit_code(self) -> u8 {
        match self {
            RedReason::Meaningful => 0,
            RedReason::NotRun => 3,
            _ => 1,
        }
    }
}

/// The verdict about the unpatched base, and what it says about the RED.
#[derive(Debug, Clone)]
pub struct Red {
    /// What the commands did on the base. `FAIL` is the expected outcome of a meaningful RED.
    pub verdict: Verdict,
    pub reason: RedReason,
    /// The protected tests that were reported as failed, sorted.
    pub failing_tests: Vec<String>,
    /// The tests in the protected files at the base, sorted.
    pub protected_tests: Vec<String>,
    /// The SHA-256 of each protected file in the checkout of the base, before any command ran.
    pub protected_sha256: BTreeMap<String, Option<String>>,
    /// Each protected file with a test in it, in path order, with what became of every case:
    /// `{"path", "cases": [{"name", "status", "failure_class", "message", "duration_ms"}]}`.
    pub files: Vec<Value>,
}

impl Red {
    #[must_use]
    pub fn meaningful(&self) -> bool {
        self.reason == RedReason::Meaningful
    }

    #[must_use]
    pub fn to_json(&self, request: &BaseRequest<'_>) -> Value {
        json!({
            "verifier": "molly-verify",
            "version": env!("CARGO_PKG_VERSION"),
            "mode": "red",
            "task": request.task.id,
            "frozen_base": request.frozen_base,
            "red": {
                "meaningful": self.meaningful(),
                "reason": self.reason.as_str(),
                "failing_tests": self.failing_tests,
                "protected_tests": self.protected_tests,
                "files": self.files,
            },
            "protected_sha256": self.protected_sha256,
            "base_outcome": self.verdict.outcome.as_str(),
            "blockers": self.verdict.blockers,
            "uncertainty": self.verdict.uncertainty,
            "isolation": self.verdict.isolation,
            "checks": self.verdict.checks,
            "commands": self.verdict.commands,
        })
    }
}

/// Run the commands of the task on the unpatched base and judge the RED. Never panics on bad
/// input; every problem becomes a refusal.
#[must_use]
pub fn verify_red(request: &BaseRequest<'_>) -> Red {
    let mut run = Run::new();
    // RED says when its commands ran: a workflow's RED record names the start and finish.
    run.times = true;
    let problems = verification_problems(&request.task.verification);
    if !problems.is_empty() {
        return refused(run.finish(Outcome::NotRun, "verification", problems));
    }
    let base = match Base::copy(
        request.repo,
        request.frozen_base,
        request.scratch.join("repository"),
    ) {
        Ok(base) => base,
        Err(error) => return refused(run.unavailable(&error)),
    };
    let own = Request {
        repo: &base.repository,
        frozen_base: &base.commit,
        candidate_base: &base.commit,
        diff: b"",
        task: request.task,
        scratch: request.scratch,
        tools: request.tools,
    };
    let workspace = match Checkout::new(&own, "workspace") {
        Ok(workspace) => workspace,
        Err(error) => return refused(run.unavailable(&error)),
    };
    run.pass("fresh_workspace", json!("<verifier scratch>/workspace"));
    run.pass("unpatched_base", json!(request.frozen_base));

    let files = match protected_files(&own) {
        Ok(files) => files,
        Err(error) => {
            let blockers = vec![format!("tests_not_listed: {error}")];
            return refused(run.finish(Outcome::NotRun, "protected_tests", blockers));
        }
    };
    let protected_sha256 = digests(workspace.path(), &files);
    let paths: Vec<_> = files
        .iter()
        .map(|file| workspace.path().join(file))
        .collect();
    let tools = match checked_tools(&own, workspace.path(), &mut run) {
        Ok(tools) => tools,
        Err(refusal) => return refused(run.finish(Outcome::NotRun, "path_dirs", vec![refusal])),
    };
    let contain = match Containment::start(
        request.scratch,
        request.repo,
        workspace.path(),
        &paths,
        &tools,
    ) {
        Ok(contain) => contain,
        Err(error) => {
            let reason = Scrubber::new(request.scratch, workspace.path()).clean(error.as_bytes());
            run.isolate(Isolation::Unavailable(reason.clone()));
            let blockers = vec![format!("isolation_unavailable: {reason}")];
            return refused(run.finish(Outcome::NotRun, "isolation", blockers));
        }
    };
    run.isolate(contain.isolation());

    let sources = rust_sources(&own, &files).unwrap_or_default();
    let protected_tests = sources
        .values()
        .flat_map(|source| test_names(source))
        .collect::<BTreeSet<_>>();
    let vendor = request.repo.join("vendor");
    let verdict = commands::verify_commands(&own, &vendor, workspace.path(), &contain, run);
    let tested = test_files(&files, &sources, &verdict.commands);
    Red {
        files: tested,
        ..judge(verdict, &protected_tests, protected_sha256)
    }
}

/// Each protected file with a test in it, with what became of every case. A Rust file has a case
/// for each function that looks like a test; a PHP file has the cases that a report gave its
/// classes.
fn test_files(files: &[String], sources: &Sources, commands: &[Value]) -> Vec<Value> {
    files
        .iter()
        .filter_map(|file| {
            let cases = match sources.get(file) {
                Some(source) => rust_cases(source, commands),
                None => reported_cases(file, commands),
            };
            (!cases.is_empty()).then(|| json!({"path": file, "cases": cases}))
        })
        .collect()
}

/// The cases of one Rust file: each test by its name, as `cargo test` reported it. A test that no
/// output names did not run. A failed test panicked, which is how a Rust test fails.
fn rust_cases(source: &str, commands: &[Value]) -> Vec<Value> {
    let outputs: Vec<&str> = commands
        .iter()
        .filter(|record| is_cargo_test(&words(&record["cmd"])))
        .filter_map(|record| record["stdout_tail"].as_str())
        .collect();
    test_names(source)
        .into_iter()
        .map(|name| {
            let status = outputs
                .iter()
                .find_map(|stdout| rust_status(stdout, &name))
                .unwrap_or("not_run");
            let failed = status == "failed";
            json!({
                "name": name,
                "status": status,
                "failure_class": failed.then_some("panic"),
                "message": failed
                    .then(|| outputs.iter().find_map(|stdout| panic_message(stdout, &name)))
                    .flatten(),
                "duration_ms": null,
            })
        })
        .collect()
}

/// The words of a command in a record.
fn words(cmd: &Value) -> Vec<String> {
    cmd.as_array()
        .map(|words| {
            words
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// What `cargo test` printed about the test `name`: `passed`, `failed` or `skipped`.
fn rust_status(stdout: &str, name: &str) -> Option<&'static str> {
    let reported = stdout.lines().find_map(|line| {
        let (full, result) = line.strip_prefix("test ")?.rsplit_once(" ... ")?;
        let full = full.strip_suffix(" - should panic").unwrap_or(full);
        (short_name(full) == name).then_some(result)
    });
    match reported {
        Some("ok") => Some("passed"),
        Some("FAILED") => Some("failed"),
        Some(result) if result.starts_with("ignored") => Some("skipped"),
        _ => failure_list(stdout)
            .iter()
            .any(|full| short_name(full) == name)
            .then_some("failed"),
    }
}

/// The first line of what the test `name` panicked with, from the `---- <name> stdout ----`
/// part of the output. `None` when the output does not have it.
fn panic_message(stdout: &str, name: &str) -> Option<String> {
    let mut lines = stdout.lines().skip_while(|line| {
        line.strip_prefix("---- ")
            .and_then(|rest| rest.strip_suffix(" stdout ----"))
            .is_none_or(|full| short_name(full) != name)
    });
    lines.next()?;
    let mut lines = lines.take_while(|line| !line.starts_with("---- ") && *line != "failures:");
    let panicked = lines.find(|line| line.contains(" panicked at "))?;
    let message = if panicked.ends_with(':') {
        lines.next()?.trim()
    } else {
        panicked.split_once(" panicked at ")?.1.trim()
    };
    (!message.is_empty()).then(|| message.chars().take(500).collect())
}

/// The cases that a report gave the classes of one PHP file.
fn reported_cases(file: &str, commands: &[Value]) -> Vec<Value> {
    commands
        .iter()
        .filter_map(|record| record["cases"].as_array())
        .flatten()
        .filter(|case| case["file"].as_str() == Some(file))
        .map(|case| {
            json!({
                "name": case["name"],
                "status": case["status"],
                "failure_class": case["failure_class"],
                "message": case["message"],
                "duration_ms": case["duration_ms"],
            })
        })
        .collect()
}

/// A RED that was refused before any command ran.
fn refused(verdict: Verdict) -> Red {
    Red {
        verdict,
        reason: RedReason::NotRun,
        failing_tests: Vec::new(),
        protected_tests: Vec::new(),
        protected_sha256: BTreeMap::new(),
        files: Vec::new(),
    }
}

/// What the verdict about the base says about the RED.
fn judge(
    verdict: Verdict,
    protected_tests: &BTreeSet<String>,
    protected_sha256: BTreeMap<String, Option<String>>,
) -> Red {
    let mut failed = failed_tests(&verdict.commands);
    let mut failing_tests: BTreeSet<String> = failed
        .iter()
        .filter(|name| protected_tests.contains(short_name(name)))
        .cloned()
        .collect();
    let mut known_tests = protected_tests.clone();
    // PHP identities are taken from the parsed JUnit cases, never from console text.
    // The command verifier already matched the JUnit inventory to the protected files.
    if verdict
        .checks
        .iter()
        .any(|check| check["check"] == "protected_tests" && check["result"] == "pass")
    {
        let php = php_assertion_failures(&verdict.commands, &protected_sha256);
        failed.extend(php.all_failed);
        failing_tests.extend(php.protected_failed);
        known_tests.extend(php.protected_tests);
    }
    let failing_tests: Vec<String> = failing_tests.into_iter().collect();
    let reason = reason(&verdict, &failed, &failing_tests);
    Red {
        verdict,
        reason,
        failing_tests,
        protected_tests: known_tests.into_iter().collect(),
        protected_sha256,
        files: Vec::new(),
    }
}

#[derive(Default)]
struct PhpFailures {
    all_failed: BTreeSet<String>,
    protected_failed: BTreeSet<String>,
    protected_tests: BTreeSet<String>,
}

fn php_assertion_failures(
    commands: &[Value],
    protected: &BTreeMap<String, Option<String>>,
) -> PhpFailures {
    let mut report = PhpFailures::default();
    for command in commands {
        let argv = words(&command["cmd"]);
        if !matches!(
            argv.first().map(String::as_str),
            Some("vendor/bin/phpunit" | "vendor/bin/pest")
        ) || command["exit_code"].as_i64() != Some(1)
        {
            continue;
        }
        let Some(cases) = command["cases"].as_array() else {
            continue;
        };
        // A crash or a bootstrap error alongside an assertion is not a reliable RED.
        let is_assertion = |case: &Value| {
            matches!(
                case["failure_class"].as_str(),
                Some(
                    "PHPUnit\\Framework\\ExpectationFailedException"
                        | "PHPUnit\\Framework\\AssertionFailedError"
                )
            )
        };
        if cases.iter().any(|case| {
            !matches!(case["status"].as_str(), Some("passed" | "failed"))
                || (case["status"] == "failed" && !is_assertion(case))
        }) {
            continue;
        }
        for case in cases {
            let (Some(class), Some(name), Some(path)) = (
                case["class"].as_str(),
                case["name"].as_str(),
                case["file"].as_str(),
            ) else {
                continue;
            };
            if class.is_empty() || name.is_empty() {
                continue;
            }
            let identity = format!("{class}::{name}");
            let is_protected = protected.get(path).is_some_and(Option::is_some);
            if is_protected {
                report.protected_tests.insert(identity.clone());
            }
            if case["status"] == "failed" {
                report.all_failed.insert(identity.clone());
                if is_protected {
                    report.protected_failed.insert(identity);
                }
            }
        }
    }
    report
}

fn reason(verdict: &Verdict, failed: &BTreeSet<String>, failing_tests: &[String]) -> RedReason {
    match verdict.outcome {
        Outcome::NotRun => return RedReason::NotRun,
        Outcome::Pass => return RedReason::BasePasses,
        Outcome::ReviewRequired => return RedReason::Unconfirmed,
        Outcome::Fail => {}
    }
    if verdict.blockers.iter().any(|blocker| unreliable(blocker)) {
        return RedReason::Unreliable;
    }
    if !failing_tests.is_empty() {
        return RedReason::Meaningful;
    }
    if failed.is_empty() {
        return RedReason::BuildFailed;
    }
    RedReason::NoProtectedTestFailed
}

/// A blocker that says the commands did not run to a result: their failure is no RED.
fn unreliable(blocker: &str) -> bool {
    [
        "timeout:",
        "resource_limit_exceeded:",
        "process_escaped_sandbox:",
        "process_escaped_group:",
        "protected_changed:",
    ]
    .iter()
    .any(|prefix| blocker.starts_with(prefix))
}

/// The tests that the commands reported as failed: `test <name> ... FAILED`, and the names in
/// the list that `cargo test` prints after `failures:`.
fn failed_tests(commands: &[Value]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for record in commands {
        if record["exit_code"].as_i64() == Some(0) {
            continue;
        }
        let stdout = record["stdout_tail"].as_str().unwrap_or_default();
        names.extend(failing_tests(stdout));
        names.extend(failure_list(stdout));
    }
    names
}

/// The names after the last `failures:` line of a test program, each on a line of its own.
fn failure_list(stdout: &str) -> Vec<String> {
    let lines: Vec<&str> = stdout.lines().collect();
    let Some(start) = lines
        .iter()
        .rposition(|line| line.trim_end() == "failures:")
    else {
        return Vec::new();
    };
    lines[start + 1..]
        .iter()
        .take_while(|line| line.starts_with("    "))
        .map(|line| line.trim())
        .filter(|name| !name.is_empty() && !name.contains(' '))
        .map(str::to_owned)
        .collect()
}

/// The name of a test without the modules it is in.
fn short_name(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn php_red_uses_verified_junit_and_exact_protected_path() {
        let file = "tests/Unit/ThingsTest.php";
        let command = |path: &str, failure: &str| {
            json!({
                "cmd": ["vendor/bin/phpunit", file], "exit_code": 1,
                "cases": [{"file": path, "class": "Tests\\Unit\\ThingsTest", "name": "test_expected", "status": "failed", "failure_class": failure}]
            })
        };
        let verdict = |raw, confirmed| Verdict {
            outcome: Outcome::Fail,
            blockers: vec!["command_failed: phpunit".into()],
            uncertainty: Vec::new(),
            checks: if confirmed {
                vec![json!({"check":"protected_tests","result":"pass"})]
            } else {
                Vec::new()
            },
            commands: vec![raw],
            isolation: Value::Null,
        };
        let protected = BTreeMap::from([(file.to_owned(), Some("pinned".into()))]);
        let assertions = "PHPUnit\\Framework\\ExpectationFailedException";
        let judge_it =
            |raw, confirmed| judge(verdict(raw, confirmed), &BTreeSet::new(), protected.clone());
        let accepted = judge_it(command(file, assertions), true);
        assert_eq!(accepted.reason, RedReason::Meaningful);
        assert_eq!(
            accepted.failing_tests,
            ["Tests\\Unit\\ThingsTest::test_expected"]
        );
        assert_eq!(
            judge_it(command("tests/OtherTest.php", assertions), true).reason,
            RedReason::NoProtectedTestFailed
        );
        assert_eq!(
            judge_it(command(file, "Illuminate\\Database\\QueryException"), true).reason,
            RedReason::BuildFailed
        );
        assert_eq!(
            judge_it(command(file, assertions), false).reason,
            RedReason::BuildFailed
        );
        assert_eq!(
            judge_it(
                json!({"cmd":["vendor/bin/phpunit",file], "exit_code":1}),
                true
            )
            .reason,
            RedReason::BuildFailed
        );
    }

    #[test]
    fn the_failure_list_after_the_last_failures_line_is_read() {
        let stdout = "running 2 tests\ntest a ... FAILED\ntest b ... ok\n\nfailures:\n\n---- a stdout ----\nboom\n\nfailures:\n    a\n    m::c\n\ntest result: FAILED. 1 passed; 2 failed\n";
        assert_eq!(failure_list(stdout), ["a", "m::c"]);
        assert_eq!(failing_tests(stdout), ["a"]);
        assert!(failure_list("test result: ok.").is_empty());
    }

    #[test]
    fn only_a_failure_of_a_protected_test_counts() {
        let verdict = |outcome: Outcome, blockers: &[&str], stdout: &str| Verdict {
            outcome,
            blockers: blockers.iter().map(|text| (*text).to_owned()).collect(),
            uncertainty: Vec::new(),
            checks: Vec::new(),
            commands: vec![json!({"exit_code": 101, "stdout_tail": stdout})],
            isolation: Value::Null,
        };
        let protected: BTreeSet<String> = ["count_works".to_owned()].into();
        let failed = "test count_works ... FAILED\n";
        let cases = [
            (
                verdict(Outcome::Fail, &["command_failed: x"], failed),
                RedReason::Meaningful,
            ),
            (
                verdict(Outcome::Fail, &["command_failed: x"], ""),
                RedReason::BuildFailed,
            ),
            (
                verdict(
                    Outcome::Fail,
                    &["command_failed: x"],
                    "test other ... FAILED\n",
                ),
                RedReason::NoProtectedTestFailed,
            ),
            (
                verdict(Outcome::Fail, &["timeout: x"], failed),
                RedReason::Unreliable,
            ),
            (verdict(Outcome::Pass, &[], ""), RedReason::BasePasses),
            (
                verdict(Outcome::ReviewRequired, &["q"], ""),
                RedReason::Unconfirmed,
            ),
            (verdict(Outcome::NotRun, &["n"], failed), RedReason::NotRun),
        ];
        for (verdict, expected) in cases {
            let red = judge(verdict, &protected, BTreeMap::new());
            assert_eq!(red.reason, expected, "{:?}", red.verdict.blockers);
            assert_eq!(red.meaningful(), expected == RedReason::Meaningful);
        }
    }

    const FAILED_RUN: &str = "running 3 tests\ntest count_works ... FAILED\ntest name_works ... ok\ntest slow ... ignored, takes long\n\nfailures:\n\n---- count_works stdout ----\n\nthread 'count_works' panicked at tests/cli.rs:9:5:\nassertion `left == right` failed\n  left: 1\n right: 2\nnote: run with `RUST_BACKTRACE=1`\n\n\nfailures:\n    count_works\n    m::lost\n\ntest result: FAILED. 1 passed; 2 failed; 1 ignored\n";

    #[test]
    fn each_rust_test_of_a_protected_file_is_a_case() {
        let source = "#[test]\nfn count_works() {}\n#[test]\nfn name_works() {}\n#[test]\n#[ignore]\nfn slow() {}\nmod m {\n    #[test]\n    fn lost() {}\n}\n#[test]\nfn never_reported() {}\n";
        let commands = [
            json!({"cmd": ["cargo", "fmt", "--check"], "stdout_tail": "test name_works ... FAILED\n"}),
            json!({"cmd": ["cargo", "test"], "stdout_tail": FAILED_RUN}),
        ];
        let cases = rust_cases(source, &commands);
        let statuses: Vec<(&str, &str)> = cases
            .iter()
            .map(|case| {
                (
                    case["name"].as_str().unwrap_or_default(),
                    case["status"].as_str().unwrap_or_default(),
                )
            })
            .collect();
        assert_eq!(
            statuses,
            [
                ("count_works", "failed"),
                ("name_works", "passed"),
                ("slow", "skipped"),
                ("lost", "failed"),
                ("never_reported", "not_run"),
            ]
        );
        assert_eq!(cases[0]["failure_class"], "panic");
        assert_eq!(cases[0]["message"], "assertion `left == right` failed");
        assert_eq!(cases[1]["failure_class"], Value::Null);
        assert_eq!(cases[3]["message"], Value::Null);
    }

    #[test]
    fn a_panic_in_the_older_format_gives_its_message_too() {
        let stdout = "---- a stdout ----\nthread 'a' panicked at 'boom', src/lib.rs:1:1\n\nfailures:\n    a\n";
        assert_eq!(
            panic_message(stdout, "a").as_deref(),
            Some("'boom', src/lib.rs:1:1")
        );
        assert_eq!(panic_message(stdout, "b"), None);
    }

    #[test]
    fn the_cases_of_a_php_file_are_those_the_report_gave_its_classes() {
        let commands = [json!({"cmd": ["vendor/bin/pest"], "cases": [
            {"class": "Tests\\ATest", "name": "it a", "file": "tests/ATest.php", "status": "failed", "failure_class": "Error", "message": null, "duration_ms": 3},
            {"class": "Tests\\BTest", "name": "it b", "file": "tests/BTest.php", "status": "passed", "failure_class": null, "message": null, "duration_ms": 1},
            {"class": "Tests\\CTest", "name": "it c", "file": null, "status": "failed", "failure_class": "Error", "message": null, "duration_ms": null},
        ]})];
        let files = [
            "tests/ATest.php".to_owned(),
            "tests/BTest.php".to_owned(),
            "composer.json".to_owned(),
        ];
        assert_eq!(
            test_files(&files, &Sources::new(), &commands),
            [
                json!({"path": "tests/ATest.php", "cases": [{"name": "it a", "status": "failed", "failure_class": "Error", "message": null, "duration_ms": 3}]}),
                json!({"path": "tests/BTest.php", "cases": [{"name": "it b", "status": "passed", "failure_class": null, "message": null, "duration_ms": 1}]}),
            ]
        );
    }

    #[test]
    fn a_test_in_a_module_is_matched_by_its_own_name() {
        assert_eq!(short_name("cli::count_works"), "count_works");
        assert_eq!(short_name("count_works"), "count_works");
    }
}
