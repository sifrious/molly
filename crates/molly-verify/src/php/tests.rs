use serde_json::{Value, json};

use super::*;
use crate::testing::{Repository, write};

/// A program that answers `--list-tests-xml <file> <paths>` like Pest and PHPUnit. The class
/// of a test is the path of its file, and the file says how many cases it has. `vendor/log`
/// in the repository gets a line for every call.
const LISTS: &str = r#"#!/bin/sh
echo "$(basename "$0") $*" >> "$LOG"
while [ "$1" != --list-tests-xml ]; do shift; done
out=$2; shift 2
echo '<?xml version="1.0"?><testSuite><tests>' > "$out"
for file in "$@"; do
  echo "<testClass name=\"$file\">" >> "$out"
  for case in $(cat "$file"); do echo "<testMethod name=\"$case\"/>" >> "$out"; done
  echo "</testClass>" >> "$out"
done
echo '</tests></testSuite>' >> "$out"
"#;

/// A repository with two protected test files. `vendor/` is not in Git, as in most projects.
fn repository(label: &str, commands: &[&str], program: &str) -> Repository {
    let mut repository = Repository::new(
        label,
        &[
            (".gitignore", "/vendor/\n"),
            ("src/Calc.php", "code"),
            ("tests/ATest.php", "one two"),
            ("tests/Unit/BTest.php", "one"),
            ("tests/data.json", "{}"),
        ],
    );
    repository.task.protected = vec!["tests/**".to_owned()];
    for command in commands {
        repository.command(command);
    }
    let log = repository.path().join("log").display().to_string();
    let program = program.replace("$LOG", &log);
    for name in ["pest", "phpunit", "pint"] {
        repository.program(&format!("vendor/bin/{name}"), &program);
    }
    repository.write(&[("vendor/a/b.php", "package"), ("vendor/a/.env", "SECRET=1")]);
    repository
}

/// What `prepare` gives, with the checks that it wrote into the verdict. The workspace is a
/// checkout in which the candidate has changed the tests and added one.
fn prepared(repository: &Repository) -> (Result<Counts, Refusal>, Vec<Value>) {
    repository.request(|request| {
        let workspace = request.scratch.join("workspace");
        write(&workspace.join("tests/ATest.php"), "one two three four");
        write(&workspace.join("tests/NewTest.php"), "one");
        let mut run = Run {
            checks: Vec::new(),
            commands: Vec::new(),
            uncertainty: Vec::new(),
        };
        let scrub = Scrubber::new(request.scratch, &workspace);
        let counts = prepare(request, &workspace, &scrub, &mut run);
        assert!(run.commands.is_empty(), "it is no command of the task");
        assert!(!request.scratch.join("base").exists(), "it is removed");
        (counts, run.checks)
    })
}

/// How the programs were called.
fn calls(repository: &Repository) -> Vec<String> {
    let log = std::fs::read_to_string(repository.path().join("log")).unwrap_or_default();
    log.lines().map(str::to_owned).collect()
}

fn vendor_check() -> Value {
    json!({"check": "vendor", "result": "pass", "detail": {"left_out": ["a/.env"]}})
}

#[test]
fn a_task_without_a_program_from_vendor_needs_nothing() {
    let commands = ["cargo test --offline", "php vendor/bin/pest"];
    let repository = repository("php-none", &commands, "");
    std::fs::remove_dir_all(repository.path().join("vendor")).expect("remove vendor");

    let (counts, checks) = prepared(&repository);

    assert_eq!(counts, Ok(Counts::new()));
    assert_eq!(checks, Vec::<Value>::new());
    assert!(!repository.scratch().join("home").exists());
    assert!(!repository.scratch().join("workspace/vendor").exists());
}

#[test]
fn the_protected_tests_are_counted_in_the_frozen_base() {
    let commands = [
        "vendor/bin/pest tests/Unit",
        "cargo test",
        "vendor/bin/phpunit tests",
        "vendor/bin/pest tests",
    ];
    let repository = repository("php-counts", &commands, LISTS);

    let (counts, checks) = prepared(&repository);

    let each = BTreeMap::from([
        ("tests/ATest.php".to_owned(), 2),
        ("tests/Unit/BTest.php".to_owned(), 1),
    ]);
    let expected = Counts::from([
        ("vendor/bin/pest".to_owned(), each.clone()),
        ("vendor/bin/phpunit".to_owned(), each),
    ]);
    assert_eq!(counts, Ok(expected.clone()));
    assert_eq!(
        checks,
        [
            vendor_check(),
            json!({"check": "protected_tests", "result": "pass", "detail": expected})
        ]
    );
    let calls = calls(&repository);
    assert_eq!(calls.len(), 2, "each program lists once: {calls:?}");
    assert!(calls[0].starts_with("pest --all --ci "), "{calls:?}");
    assert!(
        calls[1].starts_with("phpunit --all --colors=never "),
        "{calls:?}"
    );
    for call in &calls {
        assert!(
            call.ends_with(".xml tests/ATest.php tests/Unit/BTest.php"),
            "{call}"
        );
    }
}

#[test]
fn the_workspace_gets_the_packages_and_a_home_directory() {
    let repository = repository("php-vendor", &["vendor/bin/pest tests"], LISTS);

    prepared(&repository).0.expect("the counts");

    let workspace = repository.scratch().join("workspace");
    let read = |path: &str| std::fs::read_to_string(workspace.join(path)).ok();
    assert_eq!(read("vendor/a/b.php").as_deref(), Some("package"));
    assert_eq!(read("vendor/a/.env"), None);
    assert_eq!(
        read("tests/NewTest.php").as_deref(),
        Some("one"),
        "nothing else changes"
    );
    let home = std::fs::read_dir(repository.scratch().join("home")).expect("a home directory");
    assert_eq!(home.count(), 0);
}

/// A gate runs a program from `vendor/`, and it runs no test.
#[test]
fn a_gate_gets_the_packages_and_counts_nothing() {
    let mut repository = repository("php-gate", &["vendor/bin/pint --test src"], LISTS);
    repository.task.verification[0].kind = crate::Kind::Gate;

    let (counts, checks) = prepared(&repository);

    assert_eq!(counts, Ok(Counts::new()));
    assert_eq!(checks, [vendor_check()]);
    assert_eq!(calls(&repository), [""; 0]);
    assert!(
        repository
            .scratch()
            .join("workspace/vendor/bin/pint")
            .exists()
    );
}

/// Without a path, Pest and PHPUnit would list every test of the repository.
#[test]
fn a_task_without_a_protected_php_file_counts_nothing() {
    let mut repository = repository("php-unprotected", &["vendor/bin/pest tests"], LISTS);
    repository.task.protected = vec!["tests/data.json".to_owned()];

    let (counts, checks) = prepared(&repository);

    assert_eq!(counts, Ok(Counts::new()));
    assert_eq!(checks, [vendor_check()]);
    assert_eq!(calls(&repository), [""; 0]);
}

#[test]
fn a_repository_without_vendor_is_told_to_install_it() {
    let repository = repository("php-missing", &["vendor/bin/pest tests"], LISTS);
    std::fs::remove_dir_all(repository.path().join("vendor")).expect("remove vendor");

    let (counts, checks) = prepared(&repository);

    assert_eq!(
        counts,
        Err((
            "vendor",
            "vendor_unavailable: vendor/ of the repository cannot be copied (No such file or directory (os error 2)); run composer install there".to_owned()
        ))
    );
    assert_eq!(checks, Vec::<Value>::new());
}

#[test]
fn protected_files_that_git_cannot_list_stop_the_verification() {
    let mut repository = repository("php-no-base", &["vendor/bin/pest tests"], LISTS);
    repository.base = "0123456789012345678901234567890123456789".to_owned();

    let (counts, _) = prepared(&repository);

    let (check, blocker) = counts.expect_err("no such base");
    assert_eq!(check, "protected_tests");
    assert!(blocker.starts_with("tests_not_listed: "), "{blocker}");
    assert_ne!(blocker, "tests_not_listed: ");
    assert_eq!(calls(&repository), [""; 0]);
}

/// The blocker about a program that does not give a list.
fn not_listed(label: &str, program: &str, timeout_s: u64) -> String {
    let mut repository = repository(label, &["vendor/bin/pest tests"], program);
    repository.task.verification[0].timeout_s = timeout_s;
    let (counts, checks) = prepared(&repository);
    assert_eq!(checks, [vendor_check()]);
    let (check, blocker) = counts.expect_err("no list");
    assert_eq!(check, "protected_tests");
    blocker
}

#[test]
fn a_program_that_does_not_list_its_tests_stops_the_verification() {
    let needs = "To count the protected tests, vendor/bin/pest has to know --list-tests-xml and --all: PHPUnit 12.5 or later, or Pest 4 or later. The end of its output:";
    let call = "vendor/bin/pest tests/ATest.php tests/Unit/BTest.php";

    let old =
        "#!/bin/sh\necho 'PHPUnit 11.5'\necho\necho \"Unknown option in $(pwd)\" >&2\nexit 2\n";
    assert_eq!(
        not_listed("php-old", old, 60),
        format!(
            "tests_not_listed: command_failed: {call} (exit 2). {needs}\nPHPUnit 11.5\nUnknown option in <verifier scratch>/base"
        )
    );
    assert_eq!(
        not_listed("php-silent", "#!/bin/sh\n", 60),
        format!("tests_not_listed: its list cannot be used: it is empty. {needs}\n")
    );
    let cut = "#!/bin/sh\nwhile [ \"$1\" != --list-tests-xml ]; do shift; done\necho '<testSuite><tests>' > \"$2\"\n";
    assert_eq!(
        not_listed("php-cut", cut, 60),
        format!("tests_not_listed: its list cannot be used: it ends inside of <tests>. {needs}\n")
    );
    assert_eq!(
        not_listed("php-slow", "#!/bin/sh\nexec sleep 20\n", 0),
        format!("tests_not_listed: timeout: {call}. {needs}\n")
    );
}

#[test]
fn a_program_that_is_not_installed_stops_the_verification() {
    let repository = repository("php-no-program", &["vendor/bin/pest tests"], LISTS);
    std::fs::remove_file(repository.path().join("vendor/bin/pest")).expect("remove pest");
    let (_, blocker) = prepared(&repository).0.expect_err("no program");
    assert!(
        blocker.starts_with("tests_not_listed: command_unavailable: vendor/bin/pest "),
        "{blocker}"
    );
}

/// The list of one program says nothing about another one.
#[test]
fn each_program_gives_a_list_of_its_own() {
    let commands = ["vendor/bin/pest tests", "vendor/bin/phpunit tests"];
    let repository = repository("php-own-list", &commands, LISTS);
    repository.program("vendor/bin/phpunit", "#!/bin/sh\n");
    let (_, blocker) = prepared(&repository).0.expect_err("one list is missing");
    assert!(
        blocker.starts_with("tests_not_listed: its list cannot be used: it is empty."),
        "{blocker}"
    );
    assert!(
        blocker.contains("vendor/bin/phpunit has to know"),
        "{blocker}"
    );
}

/// The blocker stays short, also when the program prints a lot.
#[test]
fn only_the_end_of_a_long_output_is_in_the_blocker() {
    let program =
        "#!/bin/sh\ni=0\nwhile [ $i -lt 50 ]; do i=$((i+1)); echo \"line $i\"; done\nexit 1\n";
    let blocker = not_listed("php-long", program, 60);
    let lines: Vec<&str> = blocker.lines().skip(1).collect();
    assert_eq!(lines.len(), 12, "{blocker}");
    assert_eq!((lines[0], lines[11]), ("line 39", "line 50"));
}

#[test]
fn a_report_is_read_and_the_names_in_it_are_clean() {
    let repository = repository("php-report", &[], "");
    let scratch = repository.scratch();
    let scrub = Scrubber::new(&scratch, &scratch.join("workspace"));
    let file = scratch.join("report-0.xml");

    assert_eq!(read_report(&file, &scrub), Err("it is empty".to_owned()));

    let path = scratch.join("workspace/a.txt");
    write(
        &file,
        &format!(
            "<testsuites><testcase class=\"A\" name=\"reads {}\"><skipped/></testcase></testsuites>",
            path.display()
        ),
    );
    assert_eq!(
        read_report(&file, &scrub),
        Ok(vec![Case {
            class: "A".to_owned(),
            name: "reads <workspace>/a.txt".to_owned(),
            problem: Some("skipped".to_owned()),
        }])
    );
}
