//! Every line of `goldens.tsv` was produced by PHP 8.4 (`goldens.php` regenerates it).
//! The Rust decode and encode must print the same bytes, or fail in the same place.

use molly_phpjson::{Options, decode, encode};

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

fn rust(input: &str, depth: usize, preserve_zero_fraction: bool) -> String {
    let value = match decode(input, depth) {
        Ok(value) => value,
        Err(_) => return "ERR:decode".to_owned(),
    };
    match encode(
        &value,
        Options {
            preserve_zero_fraction,
        },
    ) {
        Ok(text) => text
            .replace('\\', "\\\\")
            .replace('\t', "\\t")
            .replace('\r', "\\r")
            .replace('\n', "\\n"),
        Err(_) => "ERR:encode".to_owned(),
    }
}

#[test]
fn rust_matches_php_on_every_golden() {
    let goldens = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/goldens.tsv"),
    )
    .expect("goldens.tsv");
    let mut checked = 0;
    let mut failures = Vec::new();

    for line in goldens.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        assert_eq!(fields.len(), 4, "malformed golden line: {line:?}");
        let input = unescape(fields[0]);
        let depth: usize = fields[1].parse().expect("depth");

        for (preserve, expected) in [(false, fields[2]), (true, fields[3])] {
            checked += 1;
            let actual = rust(&input, depth, preserve);
            if actual != expected {
                failures.push(format!(
                    "input {:?} depth {depth} preserve {preserve}\n  php:  {expected}\n  rust: {actual}",
                    fields[0]
                ));
            }
        }
    }

    assert!(
        failures.is_empty(),
        "{} of {checked} differ from PHP:\n{}",
        failures.len(),
        failures
            .iter()
            .take(40)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
