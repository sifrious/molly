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
use crate::protected::{digests, protected_files, rust_sources};
use crate::{Base, Outcome, Request, Run, Task, Verdict, commands, verification_problems};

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
    let contain = match Containment::start(request.scratch, request.repo, workspace.path(), &paths)
    {
        Ok(contain) => contain,
        Err(error) => {
            let reason = Scrubber::new(request.scratch, workspace.path()).clean(error.as_bytes());
            run.isolate(Isolation::Unavailable(reason.clone()));
            let blockers = vec![format!("isolation_unavailable: {reason}")];
            return refused(run.finish(Outcome::NotRun, "isolation", blockers));
        }
    };
    run.isolate(contain.isolation());

    let protected_tests = match rust_sources(&own, &files) {
        Ok(sources) => sources
            .values()
            .flat_map(|source| test_names(source))
            .collect::<BTreeSet<_>>(),
        Err(_) => BTreeSet::new(),
    };
    let vendor = request.repo.join("vendor");
    let verdict = commands::verify_commands(&own, &vendor, workspace.path(), &contain, run);
    judge(verdict, &protected_tests, protected_sha256)
}

/// A RED that was refused before any command ran.
fn refused(verdict: Verdict) -> Red {
    Red {
        verdict,
        reason: RedReason::NotRun,
        failing_tests: Vec::new(),
        protected_tests: Vec::new(),
        protected_sha256: BTreeMap::new(),
    }
}

/// What the verdict about the base says about the RED.
fn judge(
    verdict: Verdict,
    protected_tests: &BTreeSet<String>,
    protected_sha256: BTreeMap<String, Option<String>>,
) -> Red {
    let failed = failed_tests(&verdict.commands);
    let failing_tests: Vec<String> = failed
        .iter()
        .filter(|name| protected_tests.contains(short_name(name)))
        .cloned()
        .collect();
    let reason = reason(&verdict, &failed, &failing_tests);
    Red {
        verdict,
        reason,
        failing_tests,
        protected_tests: protected_tests.iter().cloned().collect(),
        protected_sha256,
    }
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

    #[test]
    fn a_test_in_a_module_is_matched_by_its_own_name() {
        assert_eq!(short_name("cli::count_works"), "count_works");
        assert_eq!(short_name("count_works"), "count_works");
    }
}
