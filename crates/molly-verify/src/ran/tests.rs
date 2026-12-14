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
