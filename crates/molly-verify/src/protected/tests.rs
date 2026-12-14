use super::*;
use crate::testing::Repository;

const TWO: &str = "#[test]\nfn b() {}\n\n#[test]\nfn a() {}\n\nfn helper() {}\n";

fn protect(repository: &mut Repository, patterns: &[&str]) {
    repository.task.protected = patterns.iter().map(|text| (*text).to_owned()).collect();
}

fn names(files: &[&str]) -> Vec<String> {
    files.iter().map(|file| (*file).to_owned()).collect()
}

/// Git puts such a name in quotes, unless it is asked not to, and a name can have more than one
/// line.
#[test]
fn every_name_of_the_base_is_given_as_it_is() {
    let files = [
        "a\ttab.rs",
        "a \"quote\".rs",
        "a space.rs",
        "deep/er/f.rs",
        "two\nlines.rs",
        "\u{fc}mlaut.rs",
    ];
    let texts: Vec<(&str, &str)> = files.iter().map(|file| (*file, "x")).collect();
    let repository = Repository::new("base-names", &texts);
    repository.commit(&[("later.rs", "x")]);
    let listed = base_files(&repository.path(), &repository.base);
    assert_eq!(listed, Ok(names(&files)));
}

/// The working tree and later commits say nothing about the base.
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

    let files = repository.request(protected_files);
    let expected = [
        "src/Calc.php",
        "tests/Unit/ATest.php",
        "tests/Unit/BTest.php",
        "tests/Unit/x.phpt",
        "tests/notes.md",
        "tests/\u{c4}ndern Test.php",
    ];
    assert_eq!(files, Ok(names(&expected)));
    protect(&mut repository, &[]);
    assert_eq!(repository.request(protected_files), Ok(Vec::new()));
}

/// Which files count is the question of the caller. Here only their text is read.
#[test]
fn the_tests_of_each_file_are_those_at_the_frozen_base() {
    let repository = Repository::new(
        "protected-names",
        &[
            ("tests/one.rs", TWO),
            ("tests/two.rs", "#[test]\nfn c() {}\n#[test]\nfn a() {}\n"),
            ("tests/none.rs", "#[tokio::test]\nasync fn d() {}\n"),
            ("src/lib.rs", "#[test]\nfn not_asked_for() {}\n"),
            ("tests/text.php", "#[test]\nfn no_rust() {}\n"),
        ],
    );
    repository.commit(&[("tests/one.rs", "#[test]\nfn committed_later() {}\n")]);
    repository.write(&[("tests/two.rs", "#[test]\nfn not_committed() {}\n")]);
    let files = names(&[
        "tests/none.rs",
        "tests/one.rs",
        "tests/text.php",
        "tests/two.rs",
    ]);

    let found = repository.request(|request| test_functions(request, &files));

    let expected = Functions::from([
        ("tests/one.rs".to_owned(), names(&["b", "a"])),
        ("tests/two.rs".to_owned(), names(&["c", "a"])),
    ]);
    assert_eq!(found, Ok(expected), "in the order of the file");
}

/// Which files count is the question of the caller. Here only their text is read.
#[test]
fn the_text_of_each_rust_file_is_the_one_at_the_frozen_base() {
    let helper = "fn helper() {}\n";
    let repository = Repository::new(
        "protected-sources",
        &[
            ("tests/one.rs", TWO),
            ("tests/two.rs", "#[test]\nfn c() {}\n"),
            ("tests/none.rs", helper),
            ("src/lib.rs", "#[test]\nfn not_asked_for() {}\n"),
            ("tests/text.php", "#[test]\nfn no_rust() {}\n"),
        ],
    );
    repository.commit(&[("tests/one.rs", "#[test]\nfn committed_later() {}\n")]);
    repository.write(&[("tests/two.rs", "#[test]\nfn not_committed() {}\n")]);
    let files = names(&[
        "tests/none.rs",
        "tests/one.rs",
        "tests/text.php",
        "tests/two.rs",
    ]);

    let found = repository.request(|request| rust_sources(request, &files));

    let expected = Sources::from([
        ("tests/none.rs".to_owned(), helper.to_owned()),
        ("tests/one.rs".to_owned(), TWO.to_owned()),
        ("tests/two.rs".to_owned(), "#[test]\nfn c() {}\n".to_owned()),
    ]);
    assert_eq!(found, Ok(expected));
}

/// "No protected tests" would be another reason, and the wrong one.
#[test]
fn a_base_that_is_not_there_is_an_error() {
    let mut repository = Repository::new("protected-missing", &[("tests/one.rs", TWO)]);
    protect(&mut repository, &["tests/**"]);
    repository.base = "0123456789012345678901234567890123456789".to_owned();
    let listed = base_files(&repository.path(), &repository.base);
    assert_ne!(listed.expect_err("no such base"), "");
    let files = names(&["tests/one.rs"]);
    repository.request(|request| {
        assert_ne!(protected_files(request).expect_err("no such base"), "");
        let sources = rust_sources(request, &files);
        assert_ne!(sources.expect_err("no such base"), "");
    });
}

/// Without the error the tests of this file would be missing from the list, and nobody would
/// notice that they did not run.
#[test]
fn a_protected_file_that_git_cannot_read_is_an_error() {
    let files = ["tests/one.rs", "tests/two.rs"];
    let texts = [(files[0], TWO), (files[1], "#[test]\nfn c() {}\n")];
    let repository = Repository::new("protected-unreadable", &texts);
    let name = crate::git(&repository.path(), &["rev-parse", "HEAD:tests/two.rs"]);
    let name = name.expect("the name of the object");
    let (directory, file) = name.trim().split_at(2);
    let object = format!(".git/objects/{directory}/{file}");
    std::fs::remove_file(repository.path().join(object)).expect("remove the object");

    let found = repository.request(|request| rust_sources(request, &names(&files)));
    assert_ne!(found.expect_err("no content"), "");
}
