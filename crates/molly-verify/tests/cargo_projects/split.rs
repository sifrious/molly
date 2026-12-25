//! Protected tests that two or more `cargo test` commands split between them. A test that one
//! command ran and passed counts for the run, also when another command does not run it. A test
//! that no command passed still fails, and so does a command that fails.

use super::*;

/// The test of `tests/second.rs`, which passes for the right patch and for the wrong one.
const ZERO: &str = "#[test]\nfn zero_is_zero() {\n    assert_eq!(calc::add(0, 0), 0);\n}\n";
const THIRD: &str = "tests/third.rs";
const THIRD_TEST: &str = "#[test]\nfn third_is_three() {\n    assert_eq!(calc::add(1, 2), 3);\n}\n";
const FIRST_HALF: &str = "cargo test --offline -j 2 --test first";
const SECOND_HALF: &str = "cargo test --offline -j 2 --test second";
const ALL: &str = "cargo test --offline -j 2";
/// Right for `add(0, 0)` and wrong for `add(2, 3)`, so only `adds` fails.
const OFF_BY_PRODUCT: &str = "pub fn add(a: u32, b: u32) -> u32 {\n    a + b + a * b\n}\n";

/// Two files, one command for each: `tests/first.rs` and `tests/second.rs`.
#[test]
fn two_files_split_over_two_commands_pass() {
    let project =
        Project::new("split-files", &[(SECOND, ZERO)]).with_commands(&[FIRST_HALF, SECOND_HALF]);
    assert_eq!(project.says(), (Outcome::Pass, String::new()));
}

/// Two packages of a workspace, one command for each. The root package has `tests/first.rs`, and
/// `calcb` has `calcb/tests/b.rs`, which is protected too.
#[test]
fn two_packages_split_over_two_commands_pass() {
    let workspace = "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\nmembers = [\"calcb\"]\n";
    let calcb = "[package]\nname = \"calcb\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let calcb_lib = "pub fn double(x: u32) -> u32 {\n    x * 2\n}\n";
    let calcb_test = "#[test]\nfn doubles() {\n    assert_eq!(calcb::double(2), 4);\n}\n";
    let mut project = Project::new(
        "split-packages",
        &[
            ("Cargo.toml", workspace),
            ("calcb/Cargo.toml", calcb),
            ("calcb/src/lib.rs", calcb_lib),
            ("calcb/tests/b.rs", calcb_test),
        ],
    )
    .with_commands(&[
        "cargo test --offline -j 2 -p calc",
        "cargo test --offline -j 2 -p calcb",
    ]);
    project.task.protected.push("calcb/**".to_owned());
    assert_eq!(project.says(), (Outcome::Pass, String::new()));
}

/// A command for all tests and one for a file, in either order.
#[test]
fn a_full_run_and_a_half_run_pass_in_either_order() {
    for words in [[ALL, FIRST_HALF], [FIRST_HALF, ALL]] {
        let project = Project::new("split-full", &[(SECOND, ZERO)]).with_commands(&words);
        assert_eq!(project.says(), (Outcome::Pass, String::new()), "{words:?}");
    }
}

/// A filter leaves tests out, and another command runs them all.
#[test]
fn a_filter_is_confirmed_by_a_command_that_runs_everything() {
    let project = Project::new("split-filter", &[(SECOND, ZERO)])
        .with_commands(&["cargo test --offline -j 2 adds", ALL]);
    assert_eq!(project.says(), (Outcome::Pass, String::new()));
}

/// Two commands that run the same file leave the other file out.
#[test]
fn halves_that_leave_a_protected_file_out_fail() {
    let files = [(SECOND, ZERO), (THIRD, THIRD_TEST)];
    let (outcome, says) = Project::new("split-missing", &files)
        .with_commands(&[FIRST_HALF, SECOND_HALF])
        .says();
    assert_eq!(
        (outcome, says),
        (
            Outcome::Fail,
            "tests_not_confirmed: no cargo test command reported these protected tests as ok: third_is_three".to_owned()
        )
    );

    let (outcome, says) = Project::new("split-twice", &[(SECOND, ZERO)])
        .with_commands(&[FIRST_HALF, FIRST_HALF])
        .says();
    assert_eq!(
        (outcome, says),
        (
            Outcome::Fail,
            "tests_not_confirmed: no cargo test command reported these protected tests as ok: zero_is_zero".to_owned()
        )
    );
}

/// The split runs every test, but one of them is ignored.
#[test]
fn a_split_with_an_ignored_test_fails() {
    let ignored = format!("{ZERO}#[test]\n#[ignore]\nfn later() {{}}\n");
    let (outcome, says) = Project::new("split-ignored", &[(SECOND, &ignored)])
        .with_commands(&[FIRST_HALF, SECOND_HALF])
        .says();
    assert_eq!(
        (outcome, says),
        (
            Outcome::Fail,
            "tests_not_confirmed: no cargo test command reported these protected tests as ok: later"
                .to_owned()
        )
    );
}

/// A candidate with a failing assertion makes the command that runs the file fail, and the
/// other command cannot make up for it.
#[test]
fn a_split_with_a_failing_test_fails() {
    let project =
        Project::new("split-wrong", &[(SECOND, ZERO)]).with_commands(&[FIRST_HALF, SECOND_HALF]);
    let (outcome, blockers) = says(&project.verdict(&[(LIB, OFF_BY_PRODUCT)]));
    assert_eq!(outcome, Outcome::Fail, "{blockers}");
    assert!(
        blockers.starts_with("command_failed: cargo test --offline -j 2 --test first (exit 101)"),
        "{blockers}"
    );
}

/// A third command that fails fails the run, also when the two halves pass.
#[test]
fn a_failing_command_fails_a_right_split() {
    let project = Project::new("split-third", &[(SECOND, ZERO)]).with_commands(&[
        FIRST_HALF,
        SECOND_HALF,
        "false",
    ]);
    let (outcome, says) = project.says();
    assert_eq!(
        (outcome, says),
        (Outcome::Fail, "command_failed: false (exit 1)".to_owned())
    );
}

/// One command that runs half of the protected tests still gets no PASS.
#[test]
fn one_half_command_alone_fails() {
    let project = Project::new("split-one", &[(SECOND, ZERO)]).with_commands(&[FIRST_HALF]);
    let (outcome, says) = project.says();
    assert_eq!(
        (outcome, says),
        (
            Outcome::Fail,
            "tests_not_confirmed: cargo test --offline -j 2 --test first exited 0 but did not report these protected tests as ok: zero_is_zero".to_owned()
        )
    );
}
