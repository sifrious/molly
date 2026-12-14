//! `canonical_json` against `PackFiles::canonical(json_decode($input, true))` on main.
//! Each expected string is what PHP produced for the same input (Dec 8, 2026).

use molly_seams::canonical_json_from_text;

#[test]
fn php_case_5() {
    assert_eq!(
        canonical_json_from_text("{\"1\":\"b\",\"0\":\"a\"}").expect("canonical"),
        "[\"a\",\"b\"]"
    );
}

#[test]
fn php_case_10() {
    assert_eq!(
        canonical_json_from_text("\"ctl\\u0001\\u001f\\t\\n\\\"\\\\\"").expect("canonical"),
        "\"ctl\\u0001\\u001f\\t\\n\\\"\\\\\""
    );
}

#[test]
fn php_case_11() {
    assert_eq!(
        canonical_json_from_text("{\"k\":{}}").expect("canonical"),
        "{\"k\":[]}"
    );
}

#[test]
fn php_case_12() {
    assert_eq!(
        canonical_json_from_text("{\"list\":[{}]}").expect("canonical"),
        "{\"list\":[[]]}"
    );
}

fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(character) = chars.next() {
        if character != '\\' {
            out.push(character);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('n') => out.push('\n'),
            Some('\\') => out.push('\\'),
            other => panic!("bad escape in goldens: {other:?}"),
        }
    }

    out
}

#[test]
fn canonical_json_matches_pack_files_on_every_golden() {
    let goldens = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/canonical_goldens.tsv"),
    )
    .expect("canonical_goldens.tsv");
    let mut failures = Vec::new();
    let mut checked = 0;

    for line in goldens.lines() {
        let (input, expected) = line.split_once('\t').expect("two columns");
        checked += 1;
        let actual = match canonical_json_from_text(&unescape(input)) {
            Ok(text) => text
                .replace('\\', "\\\\")
                .replace('\t', "\\t")
                .replace('\r', "\\r")
                .replace('\n', "\\n"),
            Err(_) => "ERR".to_owned(),
        };
        if actual != expected {
            failures.push(format!("{input}\n  php:  {expected}\n  rust: {actual}"));
        }
    }

    assert!(
        failures.is_empty(),
        "{} of {checked} differ from PHP:\n{}",
        failures.len(),
        failures
            .iter()
            .take(30)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(checked > 1500, "only {checked} goldens");
}
