//! The cases from the QA comments on #194 and #195, stated outright. `goldens.rs` checks
//! the same inputs against PHP's own output; these keep them readable.

use molly_phpjson::{Array, Key, Options, Value, decode, encode, key_from_str};

fn plain(input: &str) -> String {
    encode(&decode(input, 512).expect("decodes"), Options::default()).expect("encodes")
}

fn preserved(input: &str) -> String {
    encode(
        &decode(input, 512).expect("decodes"),
        Options {
            preserve_zero_fraction: true,
            ..Options::default()
        },
    )
    .expect("encodes")
}

#[test]
fn canonical_numbers_match_the_pack_files_table() {
    for (input, expected) in [
        ("1e25", "1.0e+25"),
        ("1.0e+25", "1.0e+25"),
        ("1e16", "10000000000000000.0"),
        ("1e-7", "1.0e-7"),
        ("1.5e-5", "1.5e-5"),
        ("5e-324", "5.0e-324"),
        ("-0", "0"),
        ("9223372036854775808", "9.223372036854776e+18"),
        ("18446744073709551615", "1.8446744073709552e+19"),
        (
            r#"{"a":1e25,"b":[-0,9223372036854775808]}"#,
            r#"{"a":1.0e+25,"b":[0,9.223372036854776e+18]}"#,
        ),
    ] {
        assert_eq!(preserved(input), expected, "{input}");
    }
}

#[test]
fn settings_numbers_match_the_settings_table() {
    for (input, expected) in [
        (r#"{"a":1.0}"#, r#"{"a":1}"#),
        (r#"{"a":0.0}"#, r#"{"a":0}"#),
        (r#"{"a":-0}"#, r#"{"a":0}"#),
        (r#"{"a":-0.0}"#, r#"{"a":-0}"#),
        (r#"{"a":1e16}"#, r#"{"a":10000000000000000}"#),
        (r#"{"a":1e-7}"#, r#"{"a":1.0e-7}"#),
        (r#"{"a":1e25}"#, r#"{"a":1.0e+25}"#),
        (r#"{"a":1.0e+25}"#, r#"{"a":1.0e+25}"#),
        (
            r#"{"a":9223372036854775808}"#,
            r#"{"a":9.223372036854776e+18}"#,
        ),
    ] {
        assert_eq!(plain(input), expected, "{input}");
    }
}

#[test]
fn the_literal_1_0e_plus_25_is_read_exactly() {
    assert_eq!(decode("1.0e+25", 512).expect("decodes"), Value::Float(1e25));
}

#[test]
fn objects_keyed_zero_to_n_minus_one_are_lists() {
    for (input, expected) in [
        (r#"{"0":"a"}"#, r#"["a"]"#),
        (r#"{"new":{"0":{"0":1}}}"#, r#"{"new":[[1]]}"#),
        (r#"[{"0":{}}]"#, r#"[[[]]]"#),
        (r#"{"1":"a","0":"b"}"#, r#"{"1":"a","0":"b"}"#),
        (r#"{"0":"a","2":"b"}"#, r#"{"0":"a","2":"b"}"#),
        ("{}", "[]"),
    ] {
        assert_eq!(plain(input), expected, "{input}");
    }
}

#[test]
fn numeric_string_keys_become_integer_keys_like_php() {
    assert_eq!(key_from_str("12"), Key::Int(12));
    assert_eq!(key_from_str("-5"), Key::Int(-5));
    assert_eq!(key_from_str("0"), Key::Int(0));
    for text in ["-0", "05", "+1", "1.5", " 1", "9223372036854775808", ""] {
        assert_eq!(key_from_str(text), Key::Str(text.to_owned()), "{text:?}");
    }
}

#[test]
fn setting_an_existing_key_keeps_its_place_and_is_assoc_follows_php() {
    let mut array = Array::new();
    array.set(Key::Str("b".into()), Value::Int(1));
    array.set(Key::Str("a".into()), Value::Int(2));
    array.set(Key::Str("b".into()), Value::Int(3));
    assert_eq!(array.len(), 2);
    assert_eq!(
        array.iter().next().map(|(key, _)| key.clone()),
        Some(Key::Str("b".into()))
    );
    assert!(array.is_assoc());
    array.ksort_string();
    assert_eq!(
        array.iter().next().map(|(key, _)| key.clone()),
        Some(Key::Str("a".into()))
    );

    assert!(!Array::new().is_assoc(), "an empty array is not assoc");
    assert!(!Array::from_list(vec![Value::Null]).is_assoc());
}
