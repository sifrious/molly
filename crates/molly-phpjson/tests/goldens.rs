//! Every line of `goldens.tsv` was produced by PHP 8.4 (`goldens.php` regenerates it).
//! The Rust decode and encode must print the same bytes, or fail in the same place.

use molly_phpjson::{Options, Value, decode, encode};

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

fn rust(input: &str, depth: usize, options: Options) -> String {
    let value = match decode(input, depth) {
        Ok(value) => value,
        Err(_) => return "ERR:decode".to_owned(),
    };
    match encode(&value, options) {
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
        assert_eq!(fields.len(), 6, "malformed golden line: {line:?}");
        let input = unescape(fields[0]);
        let depth: usize = fields[1].parse().expect("depth");

        let plain = Options::default();
        let cases = [
            ("plain", plain, fields[2]),
            (
                "preserved",
                Options {
                    preserve_zero_fraction: true,
                    ..plain
                },
                fields[3],
            ),
            (
                "escaped",
                Options {
                    escape_unicode: true,
                    ..plain
                },
                fields[4],
            ),
            (
                "pretty",
                Options {
                    escape_unicode: true,
                    pretty_print: true,
                    ..plain
                },
                fields[5],
            ),
        ];
        for (name, options, expected) in cases {
            checked += 1;
            let actual = rust(&input, depth, options);
            if actual != expected {
                failures.push(format!(
                    "input {:?} depth {depth} {name}\n  php:  {expected}\n  rust: {actual}",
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

/// `float_goldens.tsv` is PHP's `json_encode` of single doubles, written by
/// `goldens.php floats`. It holds ties between two shortest decimals and every power of two.
#[test]
fn floats_print_the_digits_php_prints() {
    let goldens = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/float_goldens.tsv"),
    )
    .expect("float_goldens.tsv");
    let mut checked = 0;
    let mut failures = Vec::new();

    for line in goldens.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        assert_eq!(fields.len(), 3, "malformed golden line: {line:?}");
        let bits = u64::from_str_radix(fields[0], 16).expect("bits");
        let value = Value::Float(f64::from_bits(bits));
        for (preserve_zero_fraction, expected) in [(false, fields[1]), (true, fields[2])] {
            checked += 1;
            let options = Options {
                preserve_zero_fraction,
                ..Options::default()
            };
            let actual = encode(&value, options).expect("a finite float encodes");
            if actual != expected {
                failures.push(format!("{}: php {expected}, rust {actual}", fields[0]));
            }
        }
    }

    assert!(checked > 0, "float_goldens.tsv is empty");
    assert!(
        failures.is_empty(),
        "{} of {checked} differ from PHP:\n{}",
        failures.len(),
        failures[..failures.len().min(40)].join("\n")
    );
}
