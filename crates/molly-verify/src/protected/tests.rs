use super::*;
use crate::testing::Repository;

const TWO: &str = "#[test]\nfn b() {}\n\n#[test]\nfn a() {}\n\nfn helper() {}\n";

fn protect(repository: &mut Repository, patterns: &[&str]) {
    repository.task.protected = patterns.iter().map(|text| (*text).to_owned()).collect();
}

/// The working tree and later commits say nothing about the base. Git writes a name with an
/// umlaut in quotes, unless it is asked not to.
#[test]
fn the_protected_files_are_those_of_the_frozen_base() {
    let mut repository = Repository::new(
        "protected-files",
        &[
            ("tests/Unit/BTest.php", "b"),
            ("tests/Unit/ATest.php", "a"),
            ("tests/\u{c4}ndern Test.php", "umlaut"),
            ("tests/notes.md", "n"),
            ("tests/Unit/x.phpt", "x"),
            ("src/Calc.php", "c"),
            ("src/Other.php", "o"),
        ],
    );
    repository.commit(&[("tests/LaterTest.php", "later")]);
    repository.write(&[("tests/NewTest.php", "new")]);
    protect(
        &mut repository,
        &["tests/**", "src/Calc.php", "missing.php"],
    );

    let files = repository.request(|request| protected_files(request, ".php"));
    let php = [
        "src/Calc.php",
        "tests/Unit/ATest.php",
        "tests/Unit/BTest.php",
        "tests/\u{c4}ndern Test.php",
    ];
    assert_eq!(files.expect("the files"), php);
    let none = repository.request(|request| protected_files(request, ".rs"));
    assert_eq!(none, Ok(Vec::new()));
    let all = repository.request(|request| protected_files(request, ""));
    assert_eq!(all.expect("the files").len(), php.len() + 2);
}

#[test]
fn the_test_functions_are_those_of_the_protected_rust_files() {
    let mut repository = Repository::new(
        "protected-names",
        &[
            ("tests/one.rs", TWO),
            ("tests/two.rs", "#[test]\nfn c() {}\n#[test]\nfn a() {}\n"),
            ("src/lib.rs", "#[test]\nfn not_protected() {}\n"),
            ("tests/text.md", "#[test]\nfn no_code() {}\n"),
        ],
    );
    repository.commit(&[("tests/one.rs", "#[test]\nfn committed_later() {}\n")]);
    repository.write(&[("tests/two.rs", "#[test]\nfn not_committed() {}\n")]);
    protect(&mut repository, &["tests/**"]);

    let names = repository.request(test_functions).expect("the names");
    assert_eq!(names, ["a", "b", "c"], "sorted, and each name once");
}

/// "No protected tests" would be another reason, and the wrong one.
#[test]
fn a_base_that_is_not_there_is_an_error() {
    let mut repository = Repository::new("protected-missing", &[("tests/one.rs", TWO)]);
    protect(&mut repository, &["tests/**"]);
    repository.base = "0123456789012345678901234567890123456789".to_owned();
    repository.request(|request| {
        for result in [protected_files(request, ".rs"), test_functions(request)] {
            assert_ne!(result.expect_err("no such base"), "");
        }
    });
}

/// Without the error the tests of this file would be missing from the list, and nobody would
/// notice that they did not run.
#[test]
fn a_protected_file_that_git_cannot_read_is_an_error() {
    let mut repository = Repository::new(
        "protected-unreadable",
        &[
            ("tests/one.rs", TWO),
            ("tests/two.rs", "#[test]\nfn c() {}\n"),
        ],
    );
    protect(&mut repository, &["tests/**"]);
    let name = crate::git(&repository.path(), &["rev-parse", "HEAD:tests/two.rs"]);
    let name = name.expect("the name of the object");
    let (directory, file) = name.trim().split_at(2);
    let object = format!(".git/objects/{directory}/{file}");
    std::fs::remove_file(repository.path().join(object)).expect("remove the object");

    let error = repository.request(test_functions).expect_err("no content");
    assert_ne!(error, "");
}
