use super::*;

fn list(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

#[test]
fn the_first_line_of_a_program_has_the_number_of_its_tests() {
    for (line, number) in [
        ("running 0 tests", Some(0)),
        ("running 1 test", Some(1)),
        ("running 23 tests", Some(23)),
        ("running 23 benchmarks", None),
        ("running tests", None),
        ("running -1 tests", None),
        ("running x tests", None),
        ("running 3 tests in tests/a.rs", None),
        ("     Running tests/a.rs (target/a)", None),
        (" running 3 tests", None),
        ("", None),
    ] {
        assert_eq!(number_of_tests(line), number, "{line}");
    }
}

#[test]
fn a_line_about_a_test_has_its_name_and_its_result() {
    for (line, name, result) in [
        ("test adds ... ok", "adds", "ok"),
        ("test a::b::adds ... FAILED", "a::b::adds", "FAILED"),
        ("test adds ... ignored", "adds", "ignored"),
        (
            "test adds ... ignored, too slow",
            "adds",
            "ignored, too slow",
        ),
        ("test boom - should panic ... ok", "boom", "ok"),
        ("test r#match ... ok", "r#match", "ok"),
        (
            "test src/lib.rs - add (line 4) ... ok",
            "src/lib.rs - add (line 4)",
            "ok",
        ),
        ("test a ... b ... ok", "a ... b", "ok"),
    ] {
        assert_eq!(report(line), Some((name, result)), "{line}");
    }
    for line in [
        "",
        "test",
        "test adds",
        "test adds ...",
        " test adds ... ok",
        "tests adds ... ok",
        "test result: ok. 1 passed; 0 failed",
        "garbage test adds ... ok",
    ] {
        assert_eq!(report(line), None, "{line}");
    }
}

/// The last line of a program with these numbers.
fn last(passed: usize, ignored: usize, left_out: usize) -> String {
    format!(
        "test result: ok. {passed} passed; 0 failed; {ignored} ignored; 0 measured; {left_out} filtered out; finished in 0.00s"
    )
}

#[test]
fn the_last_line_of_a_program_says_how_many_tests_were_left_out() {
    assert_eq!(left_out(&last(3, 0, 0), 3, 0), Some(0));
    assert_eq!(left_out(&last(3, 2, 41), 5, 2), Some(41));
    assert_eq!(left_out(&last(0, 0, 7), 0, 0), Some(7));
    let without_time = "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 2 filtered out";
    assert_eq!(left_out(without_time, 1, 0), Some(2));
}

/// A test that failed, a benchmark and any number that does not fit: then nobody knows what the
/// program did with the others.
#[test]
fn a_last_line_with_other_numbers_says_nothing() {
    for (line, number, ignored) in [
        (last(3, 0, 0), 4, 0),
        (last(3, 0, 0), 2, 0),
        (last(3, 1, 0), 3, 1),
        (last(3, 1, 0), 4, 0),
        (last(0, 0, 0), 0, 1),
        (last(3, 0, 0).replace("ok.", "FAILED."), 3, 0),
        (last(3, 0, 0).replace("0 failed", "1 failed"), 3, 0),
        (last(3, 0, 0).replace("0 measured", "1 measured"), 3, 0),
        (last(3, 0, 0).replace("0 filtered", "x filtered"), 3, 0),
        (last(3, 0, 0).replace("; 0 filtered out", ""), 3, 0),
        (format!(" {}", last(3, 0, 0)), 3, 0),
        ("test adds ... ok".to_owned(), 1, 0),
        (String::new(), 0, 0),
    ] {
        assert_eq!(left_out(&line, number, ignored), None, "{line}");
    }
}

/// What a program prints whose tests had these results.
fn printed(tests: &[(&str, &str)], left_out: usize) -> String {
    let plural = if tests.len() == 1 { "" } else { "s" };
    let mut text = format!("\nrunning {} test{plural}\n", tests.len());
    for (name, result) in tests {
        text.push_str(&format!("test {name} ... {result}\n"));
    }
    let ignored = tests.iter().filter(|(_, result)| *result != "ok").count();
    format!(
        "{text}\n{}\n\n",
        last(tests.len() - ignored, ignored, left_out)
    )
}

/// A program that did this, whose source files nobody has named yet.
fn program(passed: &[&str], ignored: &[&str], left_out: Option<usize>) -> Program {
    Program {
        sources: Vec::new(),
        passed: list(passed),
        ignored: list(ignored),
        left_out,
    }
}

#[test]
fn each_program_has_a_part_of_the_output() {
    assert_eq!(blocks(""), []);
    assert_eq!(blocks("test adds ... ok\n"), [], "no program began");
    let stdout = [
        printed(
            &[
                ("a", "ok"),
                ("b", "ignored, slow"),
                ("c - should panic", "ok"),
            ],
            0,
        ),
        printed(&[], 12),
        printed(&[("m::a", "ok")], 3),
    ]
    .concat();
    assert_eq!(
        blocks(&stdout),
        [
            program(&["a", "c"], &["b"], Some(0)),
            program(&[], &[], Some(12)),
            program(&["m::a"], &[], Some(3)),
        ]
    );
}

/// The candidate called `std::process::exit(0)`, or the lines are not those of a test program.
#[test]
fn a_part_without_its_last_line_has_no_number() {
    let cut = "running 2 tests\ntest a ... ok\n";
    assert_eq!(blocks(cut), [program(&["a"], &[], None)]);
    let next = format!("{cut}{}", printed(&[("b", "ok")], 0));
    assert_eq!(
        blocks(&next),
        [program(&["a"], &[], None), program(&["b"], &[], Some(0))]
    );
    let fewer = format!("{cut}{}\n", last(1, 0, 0));
    assert_eq!(blocks(&fewer), [program(&["a"], &[], None)]);
    let quiet = format!("running 2 tests\n..\n{}\n", last(2, 0, 0));
    assert_eq!(blocks(&quiet), [program(&[], &[], Some(0))], "no names");
}

/// A test can print too, with `--nocapture`. Its line has another beginning or another end then.
#[test]
fn other_lines_in_a_part_do_no_harm() {
    let stdout = format!(
        "running 2 tests\nhello\ntest a ... said so\nok\ntest b ... ok\n\n{}\ntest late ... ok\n{}\n",
        last(2, 0, 4),
        last(9, 0, 0)
    );
    assert_eq!(blocks(&stdout), [program(&["b"], &[], Some(4))]);
}

/// The source files of two programs.
fn two() -> [Vec<String>; 2] {
    [list(&["src/lib.rs", "src/a.rs"]), list(&["tests/t.rs"])]
}

#[test]
fn the_parts_belong_to_the_listed_programs_in_their_order() {
    let stdout = [printed(&[("a::x", "ok")], 0), printed(&[("y", "ok")], 1)].concat();
    let [first, second] = two();
    let mut expected = vec![
        program(&["a::x"], &[], Some(0)),
        program(&["y"], &[], Some(1)),
    ];
    expected[0].sources = first;
    expected[1].sources = second;
    assert_eq!(programs(&stdout, &two(), 0), Some(expected));
    assert_eq!(programs("", &[], 0), Some(Vec::new()));
}

/// A program with a harness of its own prints no part, and a test can print one that looks real.
#[test]
fn another_number_of_parts_cannot_be_told_apart() {
    let one = printed(&[("x", "ok")], 0);
    assert_eq!(programs("", &two(), 0), None);
    assert_eq!(programs(&one, &two(), 0), None);
    assert_eq!(programs(&one.repeat(3), &two(), 0), None);
    let none = printed(&[], 0);
    assert_eq!(programs(&format!("{one}{one}{none}"), &two(), 0), None);
}

/// In edition 2024 Cargo can print two parts about the doc tests of one crate.
#[test]
fn the_doc_tests_come_after_the_programs() {
    let tests = printed(&[("x", "ok")], 0).repeat(2);
    let documents = printed(&[("src/lib.rs - add (line 4)", "ok")], 0);
    let none = printed(&[], 0);
    for (after, crates) in [
        (none.clone(), 1),
        (documents.clone(), 1),
        (documents.repeat(2), 1),
        (documents.repeat(3), 2),
        (format!("{none}{documents}"), 2),
    ] {
        let programs = programs(&format!("{tests}{after}"), &two(), crates);
        let programs = programs.unwrap_or_else(|| panic!("{after}"));
        assert_eq!(programs.len(), 2);
        assert_eq!(programs[1].sources, ["tests/t.rs"]);
        assert_eq!(programs[1].passed, ["x"]);
    }
}

/// One of the two programs printed nothing, so the parts after it are not where they seem to be.
#[test]
fn a_part_about_doc_tests_in_the_place_of_a_program_is_seen() {
    let test = printed(&[("x", "ok")], 0);
    let documents = printed(&[("src/lib.rs - add (line 4)", "ok")], 0);
    let none = printed(&[], 0);
    let (ignored, left) = (
        printed(&[("x", "ignored")], 0),
        printed(&[("src/lib.rs - add (line 4)", "ignored")], 0),
    );
    for (stdout, crates) in [
        (format!("{test}{left}{documents}"), 1),
        (format!("{test}{test}{ignored}"), 1),
        (format!("{test}{documents}"), 1),
        (format!("{test}{none}"), 1),
        (format!("{test}{documents}{documents}"), 1),
        (format!("{test}{documents}{none}"), 2),
        (format!("{test}{test}"), 1),
        (format!("{test}{test}{test}"), 1),
        (format!("{test}{test}{documents}"), 2),
        (format!("{test}{test}{documents}{test}"), 1),
    ] {
        assert_eq!(programs(&stdout, &two(), crates), None, "{stdout}");
    }
}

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

fn passed(names: &[&str]) -> Ran {
    Ran::Passed(list(names))
}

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

fn words(text: &str) -> Vec<String> {
    list(&text.split(' ').collect::<Vec<_>>())
}

#[test]
fn the_words_that_choose_tests_are_no_options_and_no_values() {
    for (cmd, expected) in [
        ("cargo test", &[][..]),
        ("cargo test adds", &["adds"]),
        ("cargo test --lib a::tests:: --offline", &["a::tests::"]),
        ("cargo +nightly --offline test adds", &["adds"]),
        ("cargo test -- adds subs", &["adds", "subs"]),
        ("cargo test adds -- subs", &["adds", "subs"]),
        ("cargo test --offline -j 2 -p test --test a --bin b", &[]),
        (
            "cargo test --features x,y -F z --exclude c --example d --bench e",
            &[],
        ),
        (
            "cargo test --package a --jobs 2 --profile p --target t --target-dir d",
            &[],
        ),
        (
            "cargo test --manifest-path a/Cargo.toml -m b/Cargo.toml --message-format short",
            &[],
        ),
        (
            "cargo test --color never --config a.toml --lockfile-path l -Z flag -C dir",
            &[],
        ),
        ("cargo test --test=a adds", &["adds"]),
        ("cargo test --no-fail-fast --release adds", &["adds"]),
        ("cargo test -- --test-threads=2", &[]),
        ("cargo test adds -- --test-threads 2", &["adds"]),
        ("cargo test -- --test-threads=2 adds", &["adds"]),
        (
            "cargo test -- --nocapture --no-capture --show-output adds",
            &["adds"],
        ),
    ] {
        assert_eq!(chosen(&words(cmd)), Some(list(expected)), "{cmd}");
    }
}

/// Before `--` such a word is an option of Cargo, and an error.
#[test]
fn another_option_of_the_test_program_can_choose_too() {
    for option in [
        "--skip",
        "--exact",
        "--ignored",
        "--include-ignored",
        "--test",
        "--bench",
        "--list",
        "-q",
        "--skip=adds",
        "--unheard-of",
        "-p",
    ] {
        for cmd in [
            format!("cargo test -- {option}"),
            format!("cargo test adds -- {option} adds"),
            format!("cargo test -- --nocapture subs {option}"),
        ] {
            assert_eq!(chosen(&words(&cmd)), None, "{cmd}");
        }
    }
}

const TWO: &str = "#[test]\nfn x() {}\n#[test]\nfn y() {}\n";
const WITH_A_CONDITION: &str = "#[test]\nfn x() {}\n#[test]\n#[cfg(windows)]\nfn y() {}\n";
const A_MACRO: &str = "cases!(x, y);\n";
const A_HELPER: &str = "pub fn help() {}\n";

fn unknown(reason: &str) -> Option<Ran> {
    Some(Ran::Unknown(reason.to_owned()))
}

#[test]
fn a_file_in_no_program_matters_when_it_seems_to_have_tests() {
    let nowhere = |source: &str, has_to_run| doubt(Ran::Nowhere, source, has_to_run);
    for has_to_run in [true, false] {
        assert_eq!(nowhere(TWO, has_to_run), Some(Ran::Not(list(&["x", "y"]))));
        assert_eq!(nowhere(A_HELPER, has_to_run), None);
        assert_eq!(nowhere("", has_to_run), None);
    }
    assert_eq!(nowhere(A_MACRO, true), unknown("it is in no test program"));
    assert_eq!(nowhere(A_MACRO, false), None);
}

#[test]
fn a_reason_not_to_know_matters_when_the_file_seems_to_have_tests() {
    let reason = || Ran::Unknown("why".to_owned());
    assert_eq!(doubt(reason(), TWO, false), Some(reason()));
    assert_eq!(doubt(reason(), A_MACRO, true), Some(reason()));
    assert_eq!(doubt(reason(), A_MACRO, false), None);
    assert_eq!(doubt(reason(), A_HELPER, true), None);
}

/// Also when nobody sees a test in it: a program that did not end says so about every file.
#[test]
fn tests_that_did_not_pass_are_named_from_the_source_when_the_program_names_none() {
    let not = |names: &[&str]| Ran::Not(list(names));
    assert_eq!(doubt(not(&["slow"]), TWO, true), Some(not(&["slow"])));
    assert_eq!(doubt(not(&["slow"]), A_HELPER, false), Some(not(&["slow"])));
    assert_eq!(doubt(not(&[]), TWO, true), Some(not(&["x", "y"])));
    assert_eq!(doubt(not(&[]), A_HELPER, false), Some(not(&[])));
}

#[test]
fn a_file_whose_tests_passed_is_confirmed() {
    for (tests, source) in [
        (&["x", "y"][..], TWO),
        (&["a::x", "a::y"], TWO),
        (&["x", "y"], WITH_A_CONDITION),
        (&["x::case_1", "x::case_2", "y"], WITH_A_CONDITION),
        (&["x"], A_MACRO),
        (&["x"], A_HELPER),
    ] {
        for has_to_run in [true, false] {
            assert_eq!(
                doubt(passed(tests), source, has_to_run),
                Some(passed(tests)),
                "{source}"
            );
        }
    }
    // The compiler knows better than the text: `y` can be in a comment.
    assert_eq!(doubt(passed(&["x"]), TWO, true), Some(passed(&["x"])));
}

#[test]
fn a_file_that_gave_no_test_is_not_confirmed() {
    let none = "no test ran under the name of its module";
    assert_eq!(doubt(passed(&[]), TWO, false), unknown(none));
    assert_eq!(doubt(passed(&["z", "xy"]), TWO, false), unknown(none));
    assert_eq!(doubt(passed(&[]), A_MACRO, true), unknown(none));
    assert_eq!(doubt(passed(&[]), A_MACRO, false), None);
    assert_eq!(doubt(passed(&[]), A_HELPER, true), None);
}

#[test]
fn a_test_that_a_condition_took_out_is_named() {
    assert_eq!(
        doubt(passed(&["x"]), WITH_A_CONDITION, false),
        unknown("no test program has y")
    );
}

/// Every answer about a run, with the beginnings of the sources of this crate, cut at every
/// line: `Passed` comes only from a run that says `Passed` about the same tests. And nothing is
/// dropped that did not pass.
#[test]
fn the_source_never_makes_a_run_better() {
    let mut texts = vec![
        String::new(),
        A_MACRO.to_owned(),
        WITH_A_CONDITION.to_owned(),
    ];
    for source in [include_str!("tests.rs"), include_str!("../hints/tests.rs")] {
        let lines: Vec<&str> = source.lines().collect();
        texts.extend((0..lines.len()).map(|end| lines[..end].join("\n")));
        texts.extend((0..lines.len()).map(|begin| lines[begin..].join("\n")));
    }
    let runs = [
        passed(&[]),
        passed(&["x"]),
        passed(&["a::words", "y"]),
        Ran::Not(Vec::new()),
        Ran::Not(list(&["x"])),
        Ran::Nowhere,
        Ran::Unknown("why".to_owned()),
    ];
    for text in &texts {
        for run in &runs {
            for has_to_run in [true, false] {
                let answer = doubt(run.clone(), text, has_to_run);
                if let Some(Ran::Passed(tests)) = &answer {
                    assert!(!tests.is_empty());
                    assert_eq!(answer.as_ref(), Some(run), "{text}");
                }
                if matches!(run, Ran::Not(_)) {
                    assert!(matches!(answer, Some(Ran::Not(_))), "{text}");
                }
                if answer.is_none() {
                    assert_eq!(crate::hints::test_names(text), Vec::<String>::new());
                }
            }
        }
    }
}
