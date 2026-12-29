//! The cases from the QA comments on #194 and #195, stated outright. `goldens.rs` checks
//! the same inputs against PHP's own output; these keep them readable.

use molly_phpjson::{Array, DecodeError, Key, Options, Value, decode, encode, key_from_str};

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

/// Each input is exactly halfway between two 17-digit decimals that both read back as it.
#[test]
fn a_float_halfway_between_two_shortest_decimals_ends_in_the_even_digit() {
    for (input, expected) in [
        ("1125899906842624.25", "1125899906842624.2"),
        ("1125899906842624.75", "1125899906842624.8"),
        ("-1125899906842624.25", "-1125899906842624.2"),
    ] {
        assert_eq!(plain(input), expected, "{input}");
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

fn nested_arrays(n: usize) -> String {
    format!("{}{}", "[".repeat(n), "]".repeat(n))
}

fn nested_objects(n: usize) -> String {
    format!("{}1{}", "{\"a\":".repeat(n), "}".repeat(n))
}

const PHP_MAX_DEPTH: usize = 2_147_483_647;

/// PHP 8.4.23 accepts 4,998 nested arrays and 2,499 nested objects, and refuses one more
/// with `Syntax error` (its bison parser stack).
#[test]
fn nesting_stops_where_php_parser_stack_stops() {
    assert!(decode(&nested_arrays(4_998), PHP_MAX_DEPTH).is_ok());
    assert_eq!(
        decode(&nested_arrays(4_999), PHP_MAX_DEPTH),
        Err(DecodeError::Syntax)
    );
    assert!(decode(&nested_objects(2_499), PHP_MAX_DEPTH).is_ok());
    assert_eq!(
        decode(&nested_objects(2_500), PHP_MAX_DEPTH),
        Err(DecodeError::Syntax)
    );
    // Mixed: object and array alternate, 1,666 pairs (cost 6 each).
    let mixed = |n: usize| format!("{}1{}", "{\"a\":[".repeat(n), "]}".repeat(n));
    assert!(decode(&mixed(1_666), PHP_MAX_DEPTH).is_ok());
    assert_eq!(
        decode(&mixed(1_667), PHP_MAX_DEPTH),
        Err(DecodeError::Syntax)
    );
}

/// The caller's `depth` still applies below the parser stack limit.
#[test]
fn the_depth_argument_still_limits_nesting() {
    assert!(decode(&nested_arrays(511), 512).is_ok());
    assert_eq!(decode(&nested_arrays(512), 512), Err(DecodeError::Depth));
    assert_eq!(decode("[]", 1), Err(DecodeError::Depth));
}

/// Very deep input is refused, not a stack overflow, even on a 2 MiB thread.
#[test]
fn deep_input_on_a_small_stack_is_refused() {
    let handle = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let arrays = decode(&nested_arrays(100_000), PHP_MAX_DEPTH);
            let objects = decode(&nested_objects(100_000), PHP_MAX_DEPTH);
            (arrays.err(), objects.err())
        })
        .expect("thread");
    assert_eq!(
        handle.join().expect("no stack overflow"),
        (Some(DecodeError::Syntax), Some(DecodeError::Syntax))
    );
}

/// `depth` must be in 1..=2147483647, as PHP's checks say.
#[test]
fn depth_outside_php_range_is_refused() {
    assert_eq!(decode("1", 0), Err(DecodeError::BadDepth));
    assert!(decode("1", PHP_MAX_DEPTH).is_ok());
    assert_eq!(
        decode("1", PHP_MAX_DEPTH + 1),
        Err(DecodeError::DepthTooLarge)
    );
    assert_eq!(
        DecodeError::DepthTooLarge.to_string(),
        "Argument #3 ($depth) must be less than 2147483647"
    );
}

/// An object with 100,000 keys decodes in well under a second (it took 9.9 s with the
/// linear key scan), and duplicate keys keep the first position and the last value.
#[test]
fn an_object_with_many_keys_decodes_quickly_and_keeps_php_duplicate_semantics() {
    let n = 100_000;
    let text = format!(
        "{{{}}}",
        (0..n)
            .map(|i| format!("\"k{i}\":{i}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let started = std::time::Instant::now();
    let value = decode(&text, 512).expect("decodes");
    let elapsed = started.elapsed();
    let Value::Array(array) = &value else {
        panic!("object");
    };
    assert_eq!(array.len(), n);
    assert_eq!(
        array.get(&Key::Str("k99999".into())),
        Some(&Value::Int(99_999))
    );
    assert!(elapsed.as_secs_f64() < 2.0, "took {elapsed:?}");

    let duplicates = decode(r#"{"b":1,"a":2,"b":3,"1":4,"01":5}"#, 512).expect("decodes");
    let Value::Array(array) = duplicates else {
        panic!("object");
    };
    let keys: Vec<String> = array.iter().map(|(key, _)| key.to_text()).collect();
    assert_eq!(keys, ["b", "a", "1", "01"]);
    assert_eq!(array.get(&Key::Str("b".into())), Some(&Value::Int(3)));
}

/// PHP charges 2 more parser-stack slots for an array or object that already holds an
/// earlier element or member. Each row is (opener, middle value, closer, the largest nesting
/// php84 8.4.23 accepts at depth 2147483647); one level deeper is `Syntax error`.
/// The numbers come from a binary search against `json_decode`.
#[test]
fn nesting_after_an_earlier_element_costs_more_like_php() {
    let rows: [(&str, &str, &str, usize); 9] = [
        ("[1,", "2", "]", 2_499),
        ("[1,2,3,", "4", "]", 2_499),
        ("[[],", "1", "]", 2_499),
        (r#"[{"a":1},"#, "1", "]", 2_498),
        (r#"{"a":1,"b":"#, "2", "}", 1_666),
        (r#"{"a":1,"b":2,"c":"#, "3", "}", 1_666),
        (r#"{"a":{},"b":"#, "1", "}", 1_666),
        (r#"{"a":{},"b":"#, "{}", "}", 1_665),
        (r#"["x",{"k":"#, "1", "}]", 1_249),
    ];
    for (open, middle, close, most) in rows {
        let text = |n: usize| format!("{}{middle}{}", open.repeat(n), close.repeat(n));
        assert!(
            decode(&text(most), PHP_MAX_DEPTH).is_ok(),
            "{open} x {most}"
        );
        assert_eq!(
            decode(&text(most + 1), PHP_MAX_DEPTH),
            Err(DecodeError::Syntax),
            "{open} x {}",
            most + 1
        );
    }
}

/// PHP checks for empty input before it checks the depth argument.
#[test]
fn empty_input_is_a_syntax_error_before_the_depth_is_checked() {
    for depth in [0, 1, 512, PHP_MAX_DEPTH + 1] {
        assert_eq!(decode("", depth), Err(DecodeError::Syntax), "{depth}");
    }
    // Whitespace is not empty: PHP reports the depth argument first.
    assert_eq!(
        decode(" ", PHP_MAX_DEPTH + 1),
        Err(DecodeError::DepthTooLarge)
    );
    assert_eq!(decode(" ", 0), Err(DecodeError::BadDepth));
}
