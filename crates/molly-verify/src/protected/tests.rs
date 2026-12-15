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

/// Two digests by hand: a path, and the text that was hashed, or nothing.
fn digested(entries: &[(&str, Option<&str>)]) -> Digests {
    entries
        .iter()
        .map(|(path, text)| {
            let digest = text.map(|text| crate::sha256_hex(text.as_bytes()));
            ((*path).to_owned(), digest)
        })
        .collect()
}

/// The digest is the one that the rest of the verifier writes into a verdict.
#[test]
fn the_digest_of_a_file_is_the_sha256_of_its_bytes() {
    let repository = Repository::new(
        "protected-digests",
        &[("tests/one.rs", TWO), ("tests/\u{fc} two.rs", "x\n")],
    );
    let files = names(&["tests/one.rs", "tests/\u{fc} two.rs", "tests/gone.rs"]);

    let found = digests(&repository.path(), &files);

    let expected = digested(&[
        ("tests/one.rs", Some(TWO)),
        ("tests/\u{fc} two.rs", Some("x\n")),
        ("tests/gone.rs", None),
    ]);
    assert_eq!(found, expected);
}

/// A link could lead anywhere, also to a file that does not change while the one in the
/// workspace does. So it is never followed, and neither is a directory read.
#[test]
fn a_link_or_a_directory_has_no_digest() {
    let repository = Repository::new(
        "protected-digest-links",
        &[("tests/one.rs", TWO), ("tests/deep/two.rs", "x\n")],
    );
    let path = repository.path();
    std::os::unix::fs::symlink("one.rs", path.join("tests/link.rs")).expect("a link");
    std::os::unix::fs::symlink("deep", path.join("tests/folder.rs")).expect("a link");
    std::fs::create_dir(path.join("tests/dir.rs")).expect("a directory");
    let files = names(&[
        "tests/link.rs",
        "tests/folder.rs",
        "tests/dir.rs",
        "tests/deep",
    ]);

    let found = digests(&path, &files);

    let expected = digested(&[
        ("tests/link.rs", None),
        ("tests/folder.rs", None),
        ("tests/dir.rs", None),
        ("tests/deep", None),
    ]);
    assert_eq!(found, expected);
}

#[test]
fn every_file_whose_digest_is_another_one_is_named() {
    let before = digested(&[
        ("a.rs", Some("a")),
        ("b.rs", Some("b")),
        ("c.rs", Some("c")),
        ("d.rs", None),
        ("e.rs", None),
        ("f.rs", Some("f")),
    ]);
    let after = digested(&[
        ("a.rs", Some("a")),
        ("b.rs", Some("B")),
        ("c.rs", None),
        ("d.rs", Some("d")),
        ("e.rs", None),
        ("new.rs", Some("new")),
    ]);

    assert_eq!(
        changed(&before, &after),
        names(&["b.rs", "c.rs", "d.rs", "f.rs"])
    );
    assert_eq!(changed(&before, &before), Vec::<String>::new());
    assert_eq!(changed(&Digests::new(), &after), Vec::<String>::new());
}

/// Nothing depends on the order in which the files are named or read.
#[test]
fn the_order_of_the_files_does_not_matter() {
    let repository = Repository::new(
        "protected-digest-order",
        &[("b.rs", "b"), ("a.rs", "a"), ("c/d.rs", "d")],
    );
    let path = repository.path();
    let forward = digests(&path, &names(&["a.rs", "b.rs", "c/d.rs"]));
    let backward = digests(&path, &names(&["c/d.rs", "b.rs", "a.rs"]));
    assert_eq!(forward, backward);

    let before = digested(&[
        ("z.rs", Some("z")),
        ("m.rs", Some("m")),
        ("a.rs", Some("a")),
    ]);
    let after = digested(&[("a.rs", None), ("z.rs", None), ("m.rs", Some("m"))]);
    assert_eq!(changed(&before, &after), names(&["a.rs", "z.rs"]));
}
