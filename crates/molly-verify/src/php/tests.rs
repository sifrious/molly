use serde_json::{Value, json};

use super::*;
use crate::testing::{PHP, Repository, write};

/// A program that answers `--list-tests-xml <file> <paths>` like Pest and PHPUnit. The class
/// of a test is the path of its file, and the file says how many cases it has. `vendor/log`
/// in the repository gets a line for every call.
const LISTS: &str = r#"#!/usr/bin/env php
<?php
$call = [basename($argv[0]), ...array_slice($argv, 1)];
file_put_contents('$LOG', implode(' ', $call)."\n", FILE_APPEND);
$at = array_search('--list-tests-xml', $argv);
$list = "<?xml version=\"1.0\"?><testSuite><tests>\n";
foreach (array_slice($argv, $at + 2) as $file) {
    $list .= "<testClass name=\"$file\">\n";
    foreach (explode(' ', file_get_contents($file)) as $case) {
        $list .= "<testMethod name=\"$case\"/>\n";
    }
    $list .= "</testClass>\n";
}
file_put_contents($argv[$at + 1], "$list</tests></testSuite>\n");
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

/// The number of cases of each class, for each program.
type Counts = BTreeMap<String, BTreeMap<String, usize>>;

/// What `prepare` gives for all tests of the repository.
fn prepared(repository: &Repository) -> (Result<Counts, Refusal>, Vec<Value>) {
    let files = ["tests/ATest.php", "tests/Unit/BTest.php", "tests/arith.rs"];
    prepared_for(repository, &files)
}

/// What `prepare` gives for the tests in these files, with the checks that it wrote into the
/// verdict. The workspace is a checkout in which the candidate has changed the tests and added
/// one.
fn prepared_for(repository: &Repository, files: &[&str]) -> (Result<Counts, Refusal>, Vec<Value>) {
    let files: Vec<String> = files.iter().map(|file| (*file).to_owned()).collect();
    repository.request(|request| {
        let workspace = request.scratch.join("workspace");
        write(&workspace.join("tests/ATest.php"), "one two three four");
        write(&workspace.join("tests/NewTest.php"), "one");
        let mut run = Run::new();
        let scrub = Scrubber::new(request.scratch, &workspace);
        // The fake programs write down their calls outside the scratch directory.
        let contain = crate::contain::Containment::none();
        let listings = prepare(
            request,
            &request.repo.join("vendor"),
            &files,
            &workspace,
            &scrub,
            &contain,
            &mut run,
        );
        assert!(run.commands.is_empty(), "it is no command of the task");
        assert!(!request.scratch.join("base").exists(), "it is removed");
        let numbers = |(word, listing): (String, Listing)| (word, listing.numbers);
        let counts = listings.map(|listings| listings.into_iter().map(numbers).collect());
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
fn a_task_without_a_php_file_to_run_counts_nothing() {
    let repository = repository("php-unprotected", &["vendor/bin/pest tests"], LISTS);
    for files in [&[][..], &["tests/arith.rs"]] {
        let (counts, checks) = prepared_for(&repository, files);

        assert_eq!(counts, Ok(Counts::new()), "{files:?}");
        assert_eq!(checks, [vendor_check()], "{files:?}");
        assert_eq!(calls(&repository), [""; 0], "{files:?}");
        std::fs::remove_dir_all(repository.scratch()).expect("remove the scratch directory");
    }
}

/// The task can protect more tests than it wants to run.
#[test]
fn only_the_tests_in_the_given_files_are_counted() {
    let repository = repository("php-one", &["vendor/bin/pest tests"], LISTS);

    let (counts, _) = prepared_for(&repository, &["tests/Unit/BTest.php", "tests/arith.rs"]);

    let cases = BTreeMap::from([("tests/Unit/BTest.php".to_owned(), 1)]);
    let expected = Counts::from([("vendor/bin/pest".to_owned(), cases)]);
    assert_eq!(counts, Ok(expected));
    let [call] = &calls(&repository)[..] else {
        panic!("one program is asked once")
    };
    assert!(call.ends_with(" tests/Unit/BTest.php"), "{call}");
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
fn a_base_that_git_cannot_check_out_stops_the_verification() {
    let mut repository = repository("php-no-base", &["vendor/bin/pest tests"], LISTS);
    repository.base = "0123456789012345678901234567890123456789".to_owned();

    let (counts, checks) = prepared(&repository);

    let (check, blocker) = counts.expect_err("no such base");
    assert_eq!(check, "protected_tests");
    assert!(blocker.starts_with("workspace_unavailable: "), "{blocker}");
    assert_ne!(blocker, "workspace_unavailable: ");
    assert_eq!(checks, [vendor_check()]);
    assert_eq!(calls(&repository), [""; 0]);
}

#[test]
fn a_program_that_is_not_installed_stops_the_verification() {
    let repository = repository("php-no-program", &["vendor/bin/pest tests"], LISTS);
    std::fs::remove_file(repository.path().join("vendor/bin/pest")).expect("remove pest");
    let (counts, checks) = prepared(&repository);
    let (check, blocker) = counts.expect_err("no program");
    assert_eq!(check, "protected_tests");
    assert_eq!(checks, [vendor_check()]);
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
    repository.program("vendor/bin/phpunit", PHP);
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
            ..Case::default()
        }])
    );
}

/// MME-9774: a package of a path repository that the tests load is a link, and the copy of
/// `vendor/` leaves it out. That says nothing about the candidate, so nothing runs.
#[test]
fn a_linked_package_that_the_tests_load_stops_the_verification() {
    let repository = repository("php-linked", &["vendor/bin/pest tests"], LISTS);
    let list = json!({"packages": [
        {"name": "acme/linked", "install-path": "../acme/linked",
         "autoload": {"psr-4": {"Acme\\Linked\\": "src/"}}},
        {"name": "acme/assets", "install-path": "../acme/assets"},
    ]});
    repository.write(&[
        ("vendor/composer/installed.json", &list.to_string()),
        ("packages/linked/src/A.php", "<?php"),
    ]);
    let vendor = repository.path().join("vendor");
    std::fs::create_dir_all(vendor.join("acme")).expect("mkdir");
    std::os::unix::fs::symlink("../../packages/linked", vendor.join("acme/linked")).expect("link");

    let (counts, checks) = prepared(&repository);

    let (check, blocker) = counts.expect_err("refused");
    assert_eq!(check, "vendor");
    assert!(
        blocker.starts_with("linked_package_missing: acme/linked (vendor/acme/linked: autoload). "),
        "{blocker}"
    );
    assert!(
        blocker.contains("COMPOSER_MIRROR_PATH_REPOS=1 composer install"),
        "{blocker}"
    );
    assert_eq!(checks, Vec::<Value>::new());
    assert!(calls(&repository).is_empty(), "no program ran");

    // Without the autoload section nothing loads it, and the check names it.
    let list = json!({"packages": [{"name": "acme/linked", "install-path": "../acme/linked"}]});
    repository.write(&[("vendor/composer/installed.json", &list.to_string())]);
    std::fs::remove_dir_all(repository.scratch()).ok();
    let (counts, checks) = prepared(&repository);
    counts.expect("the counts");
    assert_eq!(
        checks[0]["detail"]["packages_left_out"],
        json!(["acme/linked"])
    );
}
