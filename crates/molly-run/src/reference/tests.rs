use serde_json::{Value, json};

use super::*;

fn read(value: Value) -> Result<Reference, String> {
    serde_json::from_str(&value.to_string()).map_err(|error| error.to_string())
}

/// The reference to these lines of `src/run.rs`.
fn reference(lines: &str) -> Reference {
    read(json!({"path": "src/run.rs", "lines": lines})).expect(lines)
}

fn excerpt(text: &str, lines: &str) -> Result<String, String> {
    reference(lines).excerpt(text.to_owned())
}

/// This is how the refusals of a run name it.
#[test]
fn a_reference_is_written_with_its_lines() {
    for lines in ["10-42", "1-1", "1-18446744073709551615"] {
        assert_eq!(reference(lines).to_string(), format!("src/run.rs:{lines}"));
    }
    let whole = read(json!({"path": "src/run.rs"})).expect("the whole file");
    assert_eq!(whole.to_string(), "src/run.rs");
    assert_eq!(whole.lines, None);
    assert_ne!(whole, reference("1-1"));
    assert_eq!(reference("10-42"), reference("10-42"));
}

/// The reader of the JSON puts the place in the task file behind the sentence.
#[test]
fn lines_that_are_no_range_are_refused() {
    for lines in [
        "0-3",
        "0-0",
        "5-2",
        "1-99999999999999999999",
        "7",
        "",
        "-",
        "3-",
        "-3",
        "1-2-3",
        "1 - 2",
        " 1-2",
        "+1-2",
        "01-2",
        "1\u{2013}2",
        "a-b",
        "L1-L2",
    ] {
        let sentence = format!(
            "the lines of a reference are written like \"10-42\", from the first to the last one and counted from 1, and not like \"{lines}\" at line 1 column "
        );
        let error = read(json!({"path": "src/run.rs", "lines": lines})).expect_err(lines);
        assert!(error.starts_with(&sentence), "{error}");
    }
}

#[test]
fn a_reference_has_a_path_and_lines_and_nothing_else() {
    for (value, says) in [
        (json!({"lines": "1-2"}), "missing field `path`"),
        (
            json!({"path": "a.rs", "url": "x"}),
            "unknown field `url`, expected `path` or `lines`",
        ),
        (json!({"path": "a.rs", "lines": 5}), "invalid type: integer"),
        (
            json!({"path": "a.rs", "lines": [1, 2]}),
            "invalid type: sequence",
        ),
        (json!("a.rs"), "invalid type: string"),
    ] {
        let error = read(value.clone()).expect_err("refused");
        assert!(error.contains(says), "{value}: {error}");
    }
}

const FOUR: &str = "one\ntwo\nthree\nfour\n";

/// Each line keeps its line break, so `sed -n 2,3p` gives the same bytes.
#[test]
fn an_excerpt_is_exactly_the_lines() {
    for (lines, expected) in [
        ("1-1", "one\n"),
        ("2-3", "two\nthree\n"),
        ("4-4", "four\n"),
        ("1-4", FOUR),
    ] {
        assert_eq!(excerpt(FOUR, lines).as_deref(), Ok(expected), "{lines}");
    }
    assert_eq!(excerpt("a\n\n\nb\n", "2-3").as_deref(), Ok("\n\n"));
    assert_eq!(excerpt("a\r\nb\r\nc\r\n", "2-2").as_deref(), Ok("b\r\n"));
    assert_eq!(excerpt("a\rb\nc\n", "1-1").as_deref(), Ok("a\rb\n"));
}

#[test]
fn the_last_line_needs_no_line_break() {
    let without = "one\ntwo";
    assert_eq!(excerpt(without, "2-2").as_deref(), Ok("two"));
    assert_eq!(excerpt(without, "1-2").as_deref(), Ok("one\ntwo"));
    assert_eq!(
        excerpt(without, "2-3"),
        Err("the file has 2 lines".to_owned())
    );
}

#[test]
fn a_file_with_fewer_lines_gives_the_reason() {
    for (text, lines, count) in [
        (FOUR, "4-5", 4),
        (FOUR, "5-5", 4),
        (FOUR, "10-42", 4),
        (FOUR, "1-18446744073709551615", 4),
        ("", "1-1", 0),
    ] {
        let reason = format!("the file has {count} lines");
        assert_eq!(excerpt(text, lines), Err(reason), "{lines}");
    }
}

/// One line is no "1 lines".
#[test]
fn a_file_with_one_line_says_line() {
    for (text, lines) in [
        ("one\n", "2-2"),
        ("one", "1-2"),
        ("one\n", "1-18446744073709551615"),
    ] {
        assert_eq!(
            excerpt(text, lines),
            Err("the file has 1 line".to_owned()),
            "{text:?} {lines}"
        );
    }
}

#[test]
fn without_lines_the_excerpt_is_the_whole_file() {
    let whole = read(json!({"path": "src/run.rs"})).expect("the whole file");
    for text in [FOUR, "no line break", "a\r\n", ""] {
        assert_eq!(whole.excerpt(text.to_owned()).as_deref(), Ok(text));
    }
}
