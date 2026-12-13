use std::os::unix::fs::PermissionsExt as _;

use serde_json::{Value, json};

use super::*;
use crate::Kind;
use crate::checkout::Checkout;
use crate::testing::{Repository, write};

/// Pest and PHPUnit in small. A test file has a line for each case: a class and a name. The
/// code under test is `src/code.sh`. Its function `outcome` says what becomes of a case.
const PROGRAM: &str = r#"#!/bin/sh
while [ $# -gt 0 ]; do
  case "$1" in
    --list-tests-xml|--log-junit) mode=$1; out=$2; shift 2;;
    --*) shift;;
    *) break;;
  esac
done
cases() { find "$@" -name '*.php' | sort | xargs cat; }
if [ "$mode" = --list-tests-xml ]; then
  echo '<testSuite><tests>' > "$out"
  cases "$@" | while read -r class name; do
    echo "<testClass name=\"$class\"><testMethod name=\"$name\"/></testClass>" >> "$out"
  done
  echo '</tests></testSuite>' >> "$out"
  exit 0
fi
. ./src/code.sh
echo '<testsuites>' > "$out"
cases "$@" | while read -r class name; do
  result=$(outcome "$class" "$name")
  echo "<testcase class=\"$class\" name=\"$name\">${result:+<$result/>}</testcase>" >> "$out"
done
echo '</testsuites>' >> "$out"
! grep -q '<failure/>' "$out"
"#;

/// Every case passes.
const RIGHT: &str = "outcome() { :; }\n";

const PEST: &str = "vendor/bin/pest tests";

fn repository(label: &str, commands: &[&str]) -> Repository {
    let mut repository = Repository::new(
        label,
        &[
            (".gitignore", "/vendor/\n"),
            ("src/code.sh", "outcome() { echo failure; }\n"),
            ("tests/ATest.php", "A one\nA two\n"),
            ("tests/BTest.php", "B one\n"),
            ("tests/one.rs", "#[test]\nfn a_rust_test() {}\n"),
        ],
    );
    repository.task.protected = vec!["tests/**".to_owned()];
    for command in commands {
        repository.command(command);
        let gate = command.contains("--test ");
        let last = repository.task.verification.last_mut().expect("a command");
        last.kind = if gate { Kind::Gate } else { Kind::Test };
    }
    for (name, text) in [
        ("pest", PROGRAM),
        ("phpunit", PROGRAM),
        ("pint", "#!/bin/sh\n! grep -q ugly src/code.sh\n"),
        ("other", "#!/bin/sh\n"),
    ] {
        let path = format!("vendor/bin/{name}");
        repository.write(&[(&path, text)]);
        let path = repository.path().join(path);
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("the mode");
    }
    repository
}

/// The verdict about a candidate that writes `code` to `src/code.sh`.
fn verdict(repository: &Repository, code: &str) -> Verdict {
    repository.request(|request| {
        let workspace = Checkout::new(request, "workspace").expect("a workspace");
        write(&workspace.path().join("src/code.sh"), code);
        let run = Run {
            checks: Vec::new(),
            commands: Vec::new(),
            uncertainty: Vec::new(),
        };
        verify_commands(request, workspace.path(), run)
    })
}

/// The outcome and the only blocker.
fn blocker(repository: &Repository, code: &str) -> (Outcome, String) {
    let verdict = verdict(repository, code);
    assert_eq!(verdict.blockers.len(), 1, "{:?}", verdict.blockers);
    (verdict.outcome, verdict.blockers[0].clone())
}

fn check<'a>(verdict: &'a Verdict, name: &str) -> Option<&'a Value> {
    verdict.checks.iter().find(|check| check["check"] == name)
}

#[test]
fn a_candidate_that_passes_every_protected_php_test_is_a_pass() {
    let verdict = verdict(&repository("commands-pass", &[PEST]), RIGHT);

    assert_eq!(
        (verdict.outcome, verdict.blockers.len()),
        (Outcome::Pass, 0)
    );
    let confirmed = json!({"commands": 1, "protected_tests_confirmed": ["A (2)", "B (1)"]});
    assert_eq!(
        check(&verdict, "commands").expect("a check")["detail"],
        confirmed
    );
    assert!(check(&verdict, "vendor").is_some());
    assert!(check(&verdict, "protected_tests").is_some());
    let [command] = &verdict.commands[..] else {
        panic!("{:?}", verdict.commands)
    };
    assert_eq!(command["cmd"], json!(["vendor/bin/pest", "tests"]));
    assert_eq!(
        command["added"],
        json!([
            "--colors=never",
            "--log-junit",
            "<verifier scratch>/report-0.xml"
        ])
    );
    assert_eq!(command.get("kind"), None);
}

#[test]
fn the_report_of_a_run_decides_and_not_its_exit_code() {
    let repository = repository("commands-report", &[PEST]);
    for (code, says) in [
        (
            "outcome() { [ \"$2\" = two ] && echo skipped; }\n",
            "tests_not_passed: vendor/bin/pest tests exited 0, and these protected tests did not pass: A: two (skipped)",
        ),
        (
            "exit 0\n",
            "report_unreadable: vendor/bin/pest tests exited 0, and its report cannot be read: it is empty",
        ),
        (
            "outcome() { :; }\necho '   FAILED  A > two'\n",
            "output_says_failed: vendor/bin/pest tests exited 0, and its report has no failure, but its output says that a test failed",
        ),
    ] {
        assert_eq!(blocker(&repository, code), (Outcome::Fail, says.to_owned()));
        // The scratch directory of a verification is always a new one.
        std::fs::remove_dir_all(repository.scratch()).expect("remove the scratch directory");
        std::fs::create_dir_all(repository.scratch()).expect("create the scratch directory");
    }
    assert_eq!(
        blocker(&repository, "outcome() { echo failure; }\n"),
        (
            Outcome::Fail,
            "command_failed: vendor/bin/pest tests (exit 1)".to_owned()
        )
    );
}

/// A report that another command left must not speak for a run that ended early.
#[test]
fn each_command_has_a_report_of_its_own() {
    let commands = [PEST, "vendor/bin/phpunit tests"];
    let repository = repository("commands-two", &commands);
    let code = "outcome() { :; }\n[ -e ran ] && exit 0\ntouch ran\n";
    assert_eq!(
        blocker(&repository, code),
        (
            Outcome::Fail,
            "report_unreadable: vendor/bin/phpunit tests exited 0, and its report cannot be read: it is empty".to_owned()
        )
    );
}

#[test]
fn a_command_has_to_run_every_protected_class() {
    let repository = repository("commands-class", &["vendor/bin/pest tests/ATest.php"]);
    assert_eq!(
        blocker(&repository, RIGHT),
        (
            Outcome::Fail,
            "test_classes_missing: vendor/bin/pest tests/ATest.php exited 0, and its report has no test of B".to_owned()
        )
    );
}

#[test]
fn pint_is_a_gate_next_to_the_tests() {
    let pint = "vendor/bin/pint --test src";
    let both = [pint, PEST];
    let passed = verdict(&repository("commands-gate", &both), RIGHT);
    assert_eq!(passed.outcome, Outcome::Pass, "{:?}", passed.blockers);
    assert_eq!(passed.commands[0]["kind"], "gate");
    assert_eq!(passed.commands[0].get("added"), None);

    let ugly = format!("{RIGHT}# ugly\n");
    assert_eq!(
        blocker(&repository("commands-ugly", &both), &ugly),
        (
            Outcome::Fail,
            "command_failed: vendor/bin/pint --test src (exit 1)".to_owned()
        )
    );
    let (outcome, says) = blocker(&repository("commands-only-gate", &[pint]), RIGHT);
    assert_eq!(outcome, Outcome::ReviewRequired);
    assert!(says.starts_with("no_test_command: "), "{says}");
}

#[test]
fn without_vendor_no_command_runs() {
    let repository = repository("commands-vendor", &["cargo --version", PEST]);
    std::fs::remove_dir_all(repository.path().join("vendor")).expect("remove vendor");

    let verdict = verdict(&repository, RIGHT);

    assert_eq!(verdict.outcome, Outcome::NotRun);
    assert!(verdict.blockers[0].starts_with("vendor_unavailable: "));
    assert_eq!(verdict.commands, Vec::<Value>::new());
    let last = verdict.checks.last().expect("a check");
    assert_eq!(
        (&last["check"], &last["result"]),
        (&json!("vendor"), &json!("NOT_RUN"))
    );
}

#[test]
fn a_run_without_a_protected_php_test_needs_a_review() {
    let mut repository = repository("commands-unprotected", &[PEST]);
    repository.task.protected = vec!["tests/one.rs".to_owned()];
    assert_eq!(
        blocker(&repository, RIGHT),
        (
            Outcome::ReviewRequired,
            "no_protected_tests_identified: vendor/bin/pest tests".to_owned()
        )
    );
}

#[test]
fn a_program_that_nobody_can_read_needs_a_review() {
    let commands = [PEST, "vendor/bin/other"];
    let (outcome, says) = blocker(&repository("commands-other", &commands), RIGHT);
    assert_eq!(outcome, Outcome::ReviewRequired);
    assert!(
        says.starts_with("test_run_unconfirmed: vendor/bin/other exited 0"),
        "{says}"
    );
}

#[test]
fn every_command_runs_also_after_one_that_failed() {
    let commands = ["vendor/bin/other", "bin/missing", PEST];
    let repository = repository("commands-all", &commands);
    let verdict = verdict(&repository, "outcome() { echo failure; }\n");
    assert_eq!(verdict.outcome, Outcome::NotRun);
    assert!(verdict.blockers[0].starts_with("command_unavailable: bin/missing"));
    let names: Vec<&Value> = verdict
        .commands
        .iter()
        .map(|record| &record["cmd"][0])
        .collect();
    assert_eq!(
        names,
        ["vendor/bin/other", "bin/missing", "vendor/bin/pest"]
    );
}
