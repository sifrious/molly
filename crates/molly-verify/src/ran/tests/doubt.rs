//! What the text of a file can take away from an answer, and never add to it.

use super::*;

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
    for source in [
        include_str!("../tests.rs"),
        include_str!("files.rs"),
        include_str!("words.rs"),
        include_str!("doubt.rs"),
        include_str!("../../hints/tests.rs"),
    ] {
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
