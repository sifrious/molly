//! Which tests of a file ran: its module, and the program that has it.

use super::*;

#[test]
fn the_names_of_the_tests_in_a_file_begin_with_its_module() {
    for (file, root, name) in [
        ("src/lib.rs", "src/lib.rs", ""),
        ("src/a.rs", "src/lib.rs", "a::"),
        ("src/a/tests.rs", "src/lib.rs", "a::tests::"),
        ("src/a/mod.rs", "src/main.rs", "a::"),
        ("crates/x/src/a/b.rs", "crates/x/src/lib.rs", "a::b::"),
        ("tests/t.rs", "tests/t.rs", ""),
        ("tests/common/mod.rs", "tests/t.rs", "common::"),
        ("tests/suite/one.rs", "tests/suite/main.rs", "one::"),
        ("src/bin/help.rs", "src/bin/tool.rs", "help::"),
        ("help.rs", "main.rs", "help::"),
        ("tests2/x.rs", "tests/t.rs", "tests2::x::"),
        ("shared/x.rs", "src/lib.rs", "shared::x::"),
        ("src/\u{fc}ber uns.rs", "src/lib.rs", "\u{fc}ber uns::"),
    ] {
        assert_eq!(module(file, root), name, "{file} in {root}");
    }
}

#[test]
fn a_test_is_in_the_file_with_the_longest_module_path() {
    let sources = list(&["src/lib.rs", "src/a.rs", "src/a/tests.rs", "src/ab.rs"]);
    let names = list(&[
        "root",
        "inner::one",
        "a::two",
        "a::tests::three",
        "a::more::four",
        "ab::five",
        "abc::six",
    ]);
    for (file, tests) in [
        ("src/lib.rs", &["root", "inner::one", "abc::six"][..]),
        ("src/a.rs", &["a::two", "a::more::four"]),
        ("src/a/tests.rs", &["a::tests::three"]),
        ("src/ab.rs", &["ab::five"]),
        ("src/c.rs", &[]),
    ] {
        assert_eq!(tests_in(file, &names, &sources), tests, "{file}");
    }
    assert_eq!(tests_in("src/a.rs", &names, &[]), Vec::<String>::new());
}

/// A program with these source files that did this.
fn with(sources: &[&str], passed: &[&str], ignored: &[&str], left_out: Option<usize>) -> Program {
    Program {
        sources: list(sources),
        ..program(passed, ignored, left_out)
    }
}

const LIB: [&str; 3] = ["src/lib.rs", "src/a.rs", "src/b.rs"];

#[test]
fn every_test_of_a_file_ran_when_its_program_left_none_out() {
    let programs = [
        with(&LIB, &["a::x", "b::y", "a::z"], &[], Some(0)),
        with(&["tests/t.rs"], &["t"], &[], Some(0)),
    ];
    let said = |file: &str| ran(file, &programs, Some(&[]));
    assert_eq!(said("src/a.rs"), passed(&["a::x", "a::z"]));
    assert_eq!(said("tests/t.rs"), passed(&["t"]));
    assert_eq!(said("src/lib.rs"), passed(&[]), "it has no test of its own");
    assert_eq!(said("src/c.rs"), Ran::Nowhere);
    assert_eq!(ran("src/a.rs", &[], Some(&[])), Ran::Nowhere);
}

/// Only an ignored test of the same file matters.
#[test]
fn an_ignored_test_did_not_pass() {
    let programs = [with(&LIB, &["a::x", "b::y"], &["a::slow"], Some(0))];
    let said = |file: &str| ran(file, &programs, Some(&[]));
    assert_eq!(said("src/a.rs"), Ran::Not(list(&["a::slow"])));
    assert_eq!(said("src/b.rs"), passed(&["b::y"]));
}

/// It also does not help that the tests before that moment passed.
#[test]
fn a_program_without_its_last_line_confirms_nothing() {
    let programs = [with(&LIB, &["a::x"], &[], None)];
    for file in LIB {
        assert_eq!(ran(file, &programs, Some(&[])), Ran::Not(Vec::new()));
    }
}

#[test]
fn a_word_in_the_module_path_chooses_every_test_of_the_file() {
    let programs = [with(&LIB, &["a::x"], &[], Some(2))];
    let said = |file: &str, words: &[&str]| ran(file, &programs, Some(&list(words)));
    let unknown = Ran::Unknown("tests left out in its program: 2".to_owned());
    assert_eq!(said("src/a.rs", &["a::"]), passed(&["a::x"]));
    assert_eq!(said("src/a.rs", &["b::", "a"]), passed(&["a::x"]));
    assert_eq!(
        said("src/a.rs", &["a::x"]),
        unknown,
        "only one of its tests"
    );
    assert_eq!(said("src/a.rs", &["b::"]), unknown);
    assert_eq!(said("src/a.rs", &[]), unknown);
    assert_eq!(
        said("src/lib.rs", &["a::"]),
        unknown,
        "the root has no path"
    );
    assert_eq!(
        said("src/lib.rs", &[""]),
        unknown,
        "an empty word leaves no test out"
    );
    assert_eq!(
        ran("src/a.rs", &programs, None),
        unknown,
        "nobody knows how the command chooses"
    );
    let all = [with(&LIB, &["a::x"], &[], Some(0))];
    assert_eq!(
        ran("src/a.rs", &all, None),
        passed(&["a::x"]),
        "nothing was left out, so the words do not matter"
    );
}

/// `tests/common/mod.rs` is in every test program that uses it.
#[test]
fn a_file_in_more_than_one_program_needs_one_that_ran_all_of_it() {
    let common = "tests/common/mod.rs";
    let complete = with(&["tests/a.rs", common], &["common::x"], &[], Some(0));
    let chosen = with(&["tests/b.rs", common], &[], &[], Some(1));
    let unused = with(&["tests/c.rs", common], &["c"], &[], Some(0));
    let ignored = with(&["tests/d.rs", common], &[], &["common::x"], Some(0));
    let cut = with(&["tests/e.rs", common], &["common::x"], &[], None);
    let said = |programs: &[&Program]| {
        let programs: Vec<Program> = programs.iter().copied().cloned().collect();
        let forwards = ran(common, &programs, Some(&[]));
        let backwards: Vec<Program> = programs.into_iter().rev().collect();
        assert_eq!(forwards, ran(common, &backwards, Some(&[])));
        forwards
    };
    assert_eq!(said(&[&complete, &chosen, &unused]), passed(&["common::x"]));
    assert!(matches!(said(&[&chosen, &unused]), Ran::Unknown(_)));
    assert_eq!(said(&[&unused]), passed(&[]));
    assert_eq!(said(&[&complete, &ignored]), Ran::Not(list(&["common::x"])));
    assert_eq!(said(&[&complete, &cut]), Ran::Not(Vec::new()));
}
