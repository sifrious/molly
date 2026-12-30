//! Candidates for a small PHP project, verified with the real Pest, PHPUnit and Pint. These
//! programs come from the `vendor/` of this repository, so the tests need `php` in the `PATH`
//! and one `composer install`. They need no network.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use molly_verify::{
    Kind, Outcome, Request, Task, Verdict, VerificationCommand, git, scratch_dir, verify,
};

/// The tool settings of these tests: the directory of `php` as this test process finds it
/// (`MOLLY_TEST_PATH_DIRS`, else its own `PATH`), as a person names it in `verifier.path_dirs`.
/// Laravel Herd keeps PHP under the home directory, which the verifier's sandbox denies
/// otherwise.
fn tools() -> &'static molly_verify::ToolSettings {
    static TOOLS: std::sync::OnceLock<molly_verify::ToolSettings> = std::sync::OnceLock::new();
    TOOLS.get_or_init(|| {
        let (dirs, _) = molly_verify::found_dirs(&["php"]);
        molly_verify::ToolSettings {
            path_dirs: dirs.iter().map(|dir| dir.display().to_string()).collect(),
            state_root: None,
            fenced: Vec::new(),
        }
    })
}

/// Whether `php` was found. Without it a test says `skipped: php` and passes.
fn has_php() -> bool {
    let found = !tools().path_dirs.is_empty();
    if !found {
        eprintln!("skipped: php is not on this machine");
    }
    found
}

/// The packages of this repository.
fn packages() -> PathBuf {
    let vendor = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor");
    vendor
        .canonicalize()
        .ok()
        .filter(|vendor| vendor.join("bin/pest").is_file())
        .expect("these tests run Pest, PHPUnit and Pint from vendor/: run composer install in the root of this repository")
}

/// A project with a `vendor/`, in a directory that is removed at the end of a test.
struct Project {
    root: PathBuf,
    base: String,
}

impl Project {
    fn new(label: &str, files: &[(&str, &str)]) -> Self {
        let root = scratch_dir(label);
        let php = Command::new("php").arg("--version").output();
        assert!(
            php.is_ok_and(|output| output.status.success()),
            "these tests run PHP programs: put php into the PATH"
        );
        let mut project = Self {
            root,
            base: String::new(),
        };
        write(
            &project.repo(),
            &[(".gitignore", "/vendor/\n"), (CONFIG, PHPUNIT)],
        );
        write(&project.repo(), files);
        let name = ["-c", "user.name=t", "-c", "user.email=t@localhost"];
        let commit = ["-c", "commit.gpgsign=false", "commit", "-q", "-m", "base"];
        for step in [
            &["init", "-q"][..],
            &["add", "-A"],
            &[&name[..], &commit].concat(),
        ] {
            git(&project.repo(), step).expect("git");
        }
        let base = git(&project.repo(), &["rev-parse", "HEAD"]).expect("git rev-parse");
        project.base = base.trim().to_owned();
        project
    }

    fn repo(&self) -> PathBuf {
        self.root.join("repo")
    }

    /// The scratch directory of every verification of this project. Each one leaves only the
    /// packages there.
    fn scratch(&self) -> PathBuf {
        self.root.join("scratch")
    }

    /// A small `vendor/` that loads the packages of this repository from a copy in the scratch
    /// directory. On macOS the commands may read nothing else outside the workspace, and the
    /// verifier copies `vendor/` for each candidate, which would take seconds with all packages.
    fn borrow_packages(&self) {
        let (copied, vendor) = (self.scratch().join("packages"), self.repo().join("vendor"));
        clone(&packages(), &copied);
        let real = copied.display();
        copy(&copied.join("pestphp"), &vendor.join("pestphp"));
        let autoload = format!(
            "<?php\n$loader = require '{real}/autoload.php';\n$loader->addPsr4('App\\\\', __DIR__.'/../src');\n$loader->addPsr4('Tests\\\\', __DIR__.'/../tests');\nreturn $loader;\n"
        );
        write(&vendor, &[("autoload.php", &autoload)]);
        // The list of the plugins of Pest. One of them knows the option `--ci`.
        std::fs::copy(copied.join(PLUGINS), vendor.join(PLUGINS)).expect("copy the list");
        for (name, code) in [
            (
                "pest",
                "include __DIR__.'/../pestphp/pest/bin/pest';".to_owned(),
            ),
            (
                "phpunit",
                format!(
                    "$GLOBALS['_composer_autoload_path'] = __DIR__.'/../autoload.php';\ninclude '{real}/phpunit/phpunit/phpunit';"
                ),
            ),
            (
                "pint",
                format!("include '{real}/laravel/pint/builds/pint';"),
            ),
        ] {
            let path = format!("bin/{name}");
            write(
                &vendor,
                &[(&path, &format!("#!/usr/bin/env php\n<?php\n{code}\n"))],
            );
            let mode = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(vendor.join(path), mode).expect("set the mode");
        }
    }

    /// The verdict about a candidate that writes `code` to the file of the calculator.
    fn verdict(&self, protected: &[&str], commands: &[(&str, Kind)], code: &str) -> Verdict {
        self.verdict_about(protected, None, commands, code)
    }

    /// The same, for a task that says which tests have to run.
    fn verdict_about(
        &self,
        protected: &[&str],
        required: Option<&[&str]>,
        commands: &[(&str, Kind)],
        code: &str,
    ) -> Verdict {
        let text = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
        let scratch = self.scratch();
        std::fs::create_dir_all(&scratch).expect("create the scratch directory");
        let work = scratch.join("candidate");
        let place = work.to_string_lossy().into_owned();
        git(
            &self.repo(),
            &["worktree", "add", "--detach", &place, &self.base],
        )
        .expect("git");
        write(&work, &[(CALC, code)]);
        let diff = git(&work, &["diff"]).expect("git diff");
        git(&self.repo(), &["worktree", "remove", "--force", &place]).expect("git");

        let verdict = verify(&Request {
            repo: &self.repo(),
            frozen_base: &self.base,
            candidate_base: &self.base,
            diff: diff.as_bytes(),
            task: &Task {
                id: "t".to_owned(),
                authorized_files: text(&[CALC]),
                protected: text(protected),
                required_tests: required.map(text),
                verification: commands
                    .iter()
                    .map(|(words, kind)| VerificationCommand {
                        cmd: words.split(' ').map(str::to_owned).collect(),
                        timeout_s: 120,
                        kind: *kind,
                    })
                    .collect(),
            },
            scratch: &scratch,
            tools: tools(),
        });
        for entry in std::fs::read_dir(&scratch).expect("the scratch directory") {
            let path = entry.expect("an entry").path();
            if path.file_name() != Some("packages".as_ref()) {
                let removed = if path.is_dir() {
                    std::fs::remove_dir_all(&path)
                } else {
                    std::fs::remove_file(&path)
                };
                removed.expect("remove what the verification left");
            }
        }
        verdict
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn write(root: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("create a directory");
        std::fs::write(path, text).expect("write a file");
    }
}

/// Copy a directory as `copy` does. On macOS each file is a clone, which is quicker.
fn clone(from: &Path, to: &Path) {
    std::fs::create_dir_all(to.parent().expect("a parent")).expect("create a directory");
    let flags = if cfg!(target_os = "macos") {
        "-cR"
    } else {
        "-R"
    };
    let done = Command::new("cp").arg(flags).args([from, to]).status();
    assert!(done.is_ok_and(|status| status.success()), "clone {from:?}");
}

/// Copy a directory with everything in it, also the links.
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to.parent().expect("a parent")).expect("create a directory");
    let done = Command::new("cp").arg("-R").args([from, to]).status();
    assert!(done.is_ok_and(|status| status.success()), "copy {from:?}");
}

const PLUGINS: &str = "pest-plugins.json";
const CALC: &str = "src/Calc.php";
const CONFIG: &str = "phpunit.xml";
const PHPUNIT: &str = "<phpunit bootstrap=\"vendor/autoload.php\">\n<testsuites><testsuite name=\"all\"><directory>tests</directory></testsuite></testsuites>\n</phpunit>\n";

const WRONG: &str = "<?php

namespace App;

class Calc
{
    public static function add(int $a, int $b): int
    {
        return $a - $b;
    }

    /** @return list<array{int, int}> */
    public static function doubles(): array
    {
        return [[1, 2], [2, 4]];
    }
}
";

/// The wrong code with another line in `add`.
fn add(line: &str) -> String {
    WRONG.replace("return $a - $b;", line)
}

/// A class for PHPUnit. The rows of its second test come from the code under test.
const CLASS_TEST: &str = "<?php

namespace Tests\\Unit;

use App\\Calc;
use PHPUnit\\Framework\\Attributes\\DataProviderExternal;
use PHPUnit\\Framework\\TestCase;

class CalcTest extends TestCase
{
    public function test_adds(): void
    {
        $this->assertSame(5, Calc::add(2, 3));
    }

    #[DataProviderExternal(Calc::class, 'doubles')]
    public function test_doubles(int $half, int $whole): void
    {
        $this->assertSame($whole, Calc::add($half, $half));
    }
}
";

const PEST_TEST: &str = "<?php

use App\\Calc;

it('adds', fn () => expect(Calc::add(1, 1))->toBe(2));

it('adds nothing', fn (int $a) => expect(Calc::add($a, 0))->toBe($a))->with([1, 2]);
";

const TODO_TEST: &str = "<?php\n\nit('adds negative numbers')->todo();\n";

fn project(label: &str) -> Project {
    let project = Project::new(
        label,
        &[
            (CALC, WRONG),
            ("tests/Pest.php", "<?php\n"),
            ("tests/Helper.php", "<?php\n\nfunction helper(): void {}\n"),
            ("tests/Todo/LaterTest.php", TODO_TEST),
            ("tests/Unit/AddTest.php", PEST_TEST),
            ("tests/Unit/CalcTest.php", CLASS_TEST),
        ],
    );
    project.borrow_packages();
    project
}

const RIGHT_LINE: &str = "return $a + $b;";
const UNIT: &str = "tests/Unit/**";
const CLASS: &str = "tests/Unit/CalcTest.php";
const PEST: (&str, Kind) = ("vendor/bin/pest tests/Unit", Kind::Test);
const PEST_CLASS: (&str, Kind) = ("vendor/bin/pest tests/Unit/CalcTest.php", Kind::Test);
const PHPUNIT_CLASS: (&str, Kind) = ("vendor/bin/phpunit tests/Unit/CalcTest.php", Kind::Test);

/// A pass, and on macOS one from commands that ran in the hardened sandbox (MME-9798, MME-9801).
fn confirmed(verdict: &Verdict) -> &serde_json::Value {
    assert_eq!(verdict.outcome, Outcome::Pass, "{:?}", verdict.blockers);
    if cfg!(target_os = "macos") {
        assert_eq!(
            verdict.isolation["mode"], "macos-seatbelt",
            "{}",
            verdict.isolation
        );
        assert_eq!(verdict.isolation["self_test"], "passed");
        for record in &verdict.commands {
            assert_eq!(record["sweep"]["left_running"], 0, "{record}");
        }
    }
    &verdict.checks.last().expect("a check")["detail"]["protected_tests_confirmed"]
}

#[test]
fn right_code_is_confirmed_by_pest_and_by_phpunit() {
    if !has_php() {
        return;
    }
    let project = project("php-right");
    let right = add(RIGHT_LINE);

    let pest = project.verdict(&[UNIT, "tests/Helper.php"], &[PEST], &right);
    let classes = ["Tests\\Unit\\AddTest (3)", "Tests\\Unit\\CalcTest (3)"];
    assert_eq!(confirmed(&pest), &serde_json::json!(classes));

    let both = project.verdict(&[CLASS], &[PHPUNIT_CLASS, PEST_CLASS], &right);
    assert_eq!(confirmed(&both), &serde_json::json!([classes[1]]));
}

/// Each line of code, and the beginning of the blocker about it from Pest and from PHPUnit.
#[test]
fn code_that_does_not_pass_every_protected_test_is_never_a_pass() {
    if !has_php() {
        return;
    }
    let project = project("php-wrong");
    let skips = "throw new \\PHPUnit\\Framework\\SkippedWithMessageException('not today');";
    // Pest and PHPUnit notice an `exit(0)` in the code under test and end with an error. They
    // cannot notice that another program takes the place of the process.
    let leaves = "pcntl_exec('/usr/bin/true');";
    for (line, says) in [
        (
            "return $a * $b;",
            "command_failed: {} (exit 1); failing tests: Tests\\Unit\\CalcTest: ",
        ),
        (
            leaves,
            "report_unreadable: {} exited 0, and its report cannot be read: it is empty",
        ),
        (
            skips,
            "tests_not_passed: {} exited 0, and these protected tests did not pass: Tests\\Unit\\CalcTest: ",
        ),
    ] {
        for command in [PEST_CLASS, PHPUNIT_CLASS] {
            let verdict = project.verdict(&[CLASS], &[command], &add(line));
            assert_eq!(verdict.outcome, Outcome::Fail, "{line}");
            let says = says.replace("{}", command.0);
            assert_eq!(verdict.blockers.len(), 1, "{:?}", verdict.blockers);
            assert!(
                verdict.blockers[0].starts_with(&says),
                "{:?}",
                verdict.blockers
            );
        }
    }
}

/// The number of tests comes from the frozen base. So a candidate that drops the row that it
/// does not pass is seen, and one with more rows needs a person.
#[test]
fn a_candidate_cannot_change_how_many_tests_are_expected() {
    if !has_php() {
        return;
    }
    let project = project("php-rows");
    let rows = "[[1, 2], [2, 4]]";
    for command in [PEST_CLASS, PHPUNIT_CLASS] {
        let fewer = add("return 5;").replace(rows, "[]");
        let verdict = project.verdict(&[CLASS], &[command], &fewer);
        assert_eq!(verdict.outcome, Outcome::Fail, "{:?}", verdict.blockers);

        let fewer = add(RIGHT_LINE).replace(rows, "[[1, 2]]");
        let verdict = project.verdict(&[CLASS], &[command], &fewer);
        let says = format!(
            "tests_missing: {} exited 0, and its report has fewer tests than the frozen base: Tests\\Unit\\CalcTest (2 of 3)",
            command.0
        );
        assert_eq!(
            (verdict.outcome, verdict.blockers),
            (Outcome::Fail, vec![says])
        );

        let more = add(RIGHT_LINE).replace(rows, "[[1, 2], [2, 4], [3, 6]]");
        let verdict = project.verdict(&[CLASS], &[command], &more);
        let says = format!(
            "more_tests_than_listed: {} exited 0, and its report has more tests than the frozen base: Tests\\Unit\\CalcTest (4 instead of 3)",
            command.0
        );
        assert_eq!(
            (verdict.outcome, verdict.blockers),
            (Outcome::ReviewRequired, vec![says])
        );
    }
}

#[test]
fn a_protected_test_that_the_run_leaves_out_fails() {
    if !has_php() {
        return;
    }
    let project = project("php-left-out");
    let right = add(RIGHT_LINE);

    let part = project.verdict(&[UNIT], &[PEST_CLASS], &right);
    assert_eq!(part.outcome, Outcome::Fail);
    assert_eq!(
        part.blockers,
        [
            "test_classes_missing: vendor/bin/pest tests/Unit/CalcTest.php exited 0, and its report has no test of Tests\\Unit\\AddTest"
        ]
    );

    let todo = project.verdict(
        &["tests/Todo/**"],
        &[("vendor/bin/pest tests", Kind::Test)],
        &right,
    );
    assert_eq!(todo.outcome, Outcome::Fail);
    assert_eq!(
        todo.blockers,
        [
            "tests_not_passed: vendor/bin/pest tests exited 0, and these protected tests did not pass: Tests\\Todo\\LaterTest: it adds negative numbers (skipped)"
        ]
    );
}

/// PHPUnit takes only files with a test class. The blocker has its words, so that a person
/// knows which file to take out of `protected`.
#[test]
fn phpunit_does_not_list_a_file_without_a_test_class() {
    if !has_php() {
        return;
    }
    let project = project("php-helper");
    let right = add(RIGHT_LINE);
    let files = [CLASS, "tests/Helper.php"];
    let verdict = project.verdict(&files, &[PHPUNIT_CLASS], &right);
    assert_eq!(verdict.outcome, Outcome::NotRun);
    let [blocker] = &verdict.blockers[..] else {
        panic!("{:?}", verdict.blockers)
    };
    assert!(
        blocker.starts_with("tests_not_listed: command_failed: vendor/bin/phpunit tests/Helper.php tests/Unit/CalcTest.php (exit 1)"),
        "{blocker}"
    );
    assert!(
        blocker.contains("Class Helper cannot be found in"),
        "{blocker}"
    );
    assert!(verdict.commands.is_empty());
}

#[test]
fn pint_stops_code_with_another_style() {
    if !has_php() {
        return;
    }
    let project = project("php-pint");
    let pint = ("vendor/bin/pint --test src", Kind::Gate);
    let right = add(RIGHT_LINE);
    confirmed(&project.verdict(&[CLASS], &[pint, PEST_CLASS], &right));

    let ugly = right.replace("$a + $b", "$a+$b");
    let verdict = project.verdict(&[CLASS], &[pint, PEST_CLASS], &ugly);
    assert_eq!(verdict.outcome, Outcome::Fail);
    assert_eq!(
        verdict.blockers,
        ["command_failed: vendor/bin/pint --test src (exit 1)"]
    );
}

/// Once with all packages of this repository, as a project has them after `composer install`.
/// Its autoloader knows the namespace of this repository.
#[test]
fn a_project_with_all_its_packages_passes_the_gate_and_the_tests() {
    if !has_php() {
        return;
    }
    let ours = |text: &str| {
        text.replace("App", "Sifrious\\Molly")
            .replace("namespace Tests", "namespace Sifrious\\Molly\\Tests")
    };
    let project = Project::new(
        "php-full",
        &[(CALC, &ours(WRONG)), (CLASS, &ours(CLASS_TEST))],
    );
    copy(&packages(), &project.repo().join("vendor"));
    let pint = ("vendor/bin/pint --test src/Calc.php", Kind::Gate);
    let right = ours(&add(RIGHT_LINE));

    let verdict = project.verdict(&[CLASS], &[pint, PEST_CLASS, PHPUNIT_CLASS], &right);
    let confirmed = confirmed(&verdict);
    assert_eq!(
        confirmed,
        &serde_json::json!(["Sifrious\\Molly\\Tests\\Unit\\CalcTest (3)"])
    );
}

#[path = "php_projects/classes.rs"]
mod classes;
#[cfg(target_os = "macos")]
#[path = "php_projects/network.rs"]
mod network;

#[test]
fn pest_plugin_cache_is_required_without_weakening_only_accounting() {
    if !has_php() {
        return;
    }
    let only = PEST_TEST.replace("->toBe(2));", "->toBe(2))->only();");
    let project = Project::new(
        "pest-plugin-cache",
        &[
            (CALC, WRONG),
            ("tests/Pest.php", "<?php\n"),
            ("tests/Unit/AddTest.php", &only),
            ("tests/Unit/CalcTest.php", CLASS_TEST),
        ],
    );
    project.borrow_packages();
    let cache = project.repo().join("vendor").join(PLUGINS);
    let original = std::fs::read(&cache).expect("trusted Pest plugin cache");
    std::fs::remove_file(&cache).expect("remove cache");
    let right = add(RIGHT_LINE);

    let missing = project.verdict(&[UNIT], &[PEST], &right);
    assert_eq!(missing.outcome, Outcome::NotRun);
    assert!(
        missing.blockers[0].starts_with("pest_plugin_cache_unavailable:"),
        "{:?}",
        missing.blockers
    );
    assert!(missing.blockers[0].contains("pest:dump-plugins"));
    assert!(missing.commands.is_empty());

    std::fs::write(&cache, "not JSON").expect("malformed cache");
    let malformed = project.verdict(&[UNIT], &[PEST], &right);
    assert_eq!(
        (malformed.outcome, malformed.blockers),
        (missing.outcome, missing.blockers.clone())
    );
    std::fs::remove_file(&cache).expect("remove malformed cache");
    std::fs::create_dir(&cache).expect("nonregular cache");
    let nonregular = project.verdict(&[UNIT], &[PEST], &right);
    assert_eq!(
        (nonregular.outcome, nonregular.blockers),
        (missing.outcome, missing.blockers)
    );
    std::fs::remove_dir(&cache).expect("remove directory");

    let phpunit = project.verdict(&[CLASS], &[PHPUNIT_CLASS], &right);
    assert_eq!(
        confirmed(&phpunit),
        &serde_json::json!(["Tests\\Unit\\CalcTest (3)"])
    );

    std::fs::write(&cache, original).expect("restore official cache");
    let incomplete = project.verdict(&[UNIT], &[PEST], &right);
    assert_eq!(
        incomplete.outcome,
        Outcome::Fail,
        "{:?}",
        incomplete.blockers
    );
    assert!(
        incomplete
            .blockers
            .iter()
            .any(|line| line.starts_with("test_classes_missing:")
                || line.starts_with("tests_not_run:")),
        "{:?}",
        incomplete.blockers
    );
    std::fs::remove_file(&cache).expect("remove restored cache");
    write(
        &project.repo(),
        &[(
            "vendor/pestphp/pest-plugin/src/Loader.php",
            "<?php // a different loader at the same path",
        )],
    );
    let unknown_loader = project.verdict(&[UNIT], &[PEST], &right);
    assert!(
        !unknown_loader
            .blockers
            .iter()
            .any(|line| line.starts_with("pest_plugin_cache_unavailable:")),
        "{:?}",
        unknown_loader.blockers
    );
}
