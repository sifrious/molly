//! `canonical_json` against `PackFiles::canonical(json_decode($input, true))` on main.
//! Each expected string is what PHP produced for the same input (Dec 8, 2026).

use molly_seams::canonical_json_from_text;

#[test]
fn php_case_0() {
    assert_eq!(
        canonical_json_from_text("{\"b\":1,\"a\":2}").expect("canonical"),
        "{\"a\":2,\"b\":1}"
    );
}

#[test]
fn php_case_1() {
    assert_eq!(canonical_json_from_text("{}").expect("canonical"), "[]");
}

#[test]
fn php_case_2() {
    assert_eq!(canonical_json_from_text("[]").expect("canonical"), "[]");
}

#[test]
fn php_case_3() {
    assert_eq!(
        canonical_json_from_text(
            "{\"z\":{\"y\":[3,{\"d\":1,\"c\":2}],\"x\":null},\"a\":\"/path/é\"}"
        )
        .expect("canonical"),
        "{\"a\":\"/path/é\",\"z\":{\"x\":null,\"y\":[3,{\"c\":2,\"d\":1}]}}"
    );
}

#[test]
fn php_case_4() {
    assert_eq!(
        canonical_json_from_text("{\"0\":\"a\",\"1\":\"b\"}").expect("canonical"),
        "[\"a\",\"b\"]"
    );
}

#[test]
fn php_case_5() {
    assert_eq!(
        canonical_json_from_text("{\"1\":\"b\",\"0\":\"a\"}").expect("canonical"),
        "[\"a\",\"b\"]"
    );
}

#[test]
fn php_case_6() {
    assert_eq!(
        canonical_json_from_text("{\"10\":\"x\",\"2\":\"y\",\"1\":\"z\"}").expect("canonical"),
        "{\"1\":\"z\",\"10\":\"x\",\"2\":\"y\"}"
    );
}

#[test]
fn php_case_7() {
    assert_eq!(
        canonical_json_from_text("{\"B\":1,\"a\":2,\"_\":3,\"A\":4}").expect("canonical"),
        "{\"A\":4,\"B\":1,\"_\":3,\"a\":2}"
    );
}

#[test]
fn php_case_8() {
    assert_eq!(
        canonical_json_from_text("[1.5,1.0,-0.25,0,true,false,null]").expect("canonical"),
        "[1.5,1.0,-0.25,0,true,false,null]"
    );
}

#[test]
fn php_case_9() {
    assert_eq!(
        canonical_json_from_text("\"line\\u2028sep\\u2029end\"").expect("canonical"),
        "\"line\\u2028sep\\u2029end\""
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
