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
    assert_eq!(
        files,
        [
            "src/Calc.php",
            "tests/Unit/ATest.php",
            "tests/Unit/BTest.php",
            "tests/\u{c4}ndern Test.php"
        ]
    );
    assert_eq!(
        repository.request(|request| protected_files(request, ".rs")),
        [""; 0]
    );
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
    repository.write(&[("tests/one.rs", "#[test]\nfn changed() {}\n")]);
    protect(&mut repository, &["tests/**"]);

    let names = repository.request(test_functions);
    assert_eq!(names, ["a", "b", "c"], "sorted, and each name once");
}

#[test]
fn a_base_that_is_not_there_has_no_protected_files() {
    let mut repository = Repository::new("protected-missing", &[("tests/one.rs", TWO)]);
    protect(&mut repository, &["tests/**"]);
    repository.base = "0123456789012345678901234567890123456789".to_owned();
    repository.request(|request| {
        assert_eq!(protected_files(request, ".rs"), [""; 0]);
        assert_eq!(test_functions(request), [""; 0]);
    });
}
