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
