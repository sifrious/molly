//! `json_last_error()` codes. Every expected code below was read from PHP 8.4.23 with
//! `json_decode($text, true, $depth); echo json_last_error();`, and the differential harness
//! (`fuzz/php_differential.rs`) checks the same mapping on random input.

use molly_phpjson::{
    DecodeError, DecodeOptions, EncodeError, ErrorCode, Options, Value, decode, decode_error_code,
    decode_with, encode,
};

#[test]
fn decode_error_codes_match_php() {
    for (text, expected) in [
        ("[1]", 0),
        ("", 4),
        ("{", 4),
        ("[1,]", 4),
        ("1 2", 4),
        ("\"\\x\"", 4),
        ("\"\\u12G4\"", 4),
        ("\u{feff}1", 4),
        ("tru", 4),
        ("1.\u{1}", 4),
        ("{1:2}", 4),
        ("{\"a\":1}}", 4),
        ("[1 ]]", 4),
        ("{\"a\":1,]", 4),
        ("[1,}", 4),
        // A control character where a token starts, or in a string.
        ("\"a\u{1}b\"", 3),
        ("\"a\nb\"", 3),
        ("\"\t\"", 3),
        ("\u{1}", 3),
        ("1\u{0}", 3),
        ("{\u{1}", 3),
        ("[1\u{1}]", 3),
        ("1 \u{1}", 3),
        ("{\"a\"\u{1}:1}", 3),
        ("\"\u{7f}\"", 0),
        // An unterminated string is read as ending in a NUL.
        ("\"abc", 3),
        ("1\"", 3),
        ("[1,\u{1}]", 3),
        // The wrong closing bracket.
        ("[1}", 2),
        ("{\"a\":1]", 2),
        ("[}", 2),
        ("{]", 2),
        ("[[1]}", 2),
        ("{\"a\":[1}", 2),
        // Lone surrogates, even when the rest of the escape is malformed.
        ("\"\\ud800\"", 10),
        ("\"\\udc00\"", 10),
        ("\"\\ud800\\u0041\"", 10),
        ("\"\\ud800\\u12G4\"", 10),
        ("\"\\ud83d\\ude0\"", 10),
        ("\"\\ud800\u{1}\"", 10),
    ] {
        assert_eq!(decode_error_code(text, 512).code(), expected, "{text:?}");
    }
}

#[test]
fn depth_is_code_1_and_a_bad_depth_argument_is_not_an_error_code() {
    assert_eq!(decode_error_code("[[1]]", 1), ErrorCode::Depth);
    assert_eq!(decode_error_code("[[1]]", 3), ErrorCode::None);
    // PHP raises ValueError for these and leaves json_last_error() at 0.
    assert_eq!(decode_error_code("1", 0), ErrorCode::None);
    assert_eq!(decode_error_code("1", 2_147_483_648), ErrorCode::None);
    assert_eq!(DecodeError::BadDepth.php_error_code(), ErrorCode::None);
    assert_eq!(DecodeError::DepthTooLarge.php_error_code(), ErrorCode::None);
}

#[test]
fn error_values_map_to_their_php_codes() {
    assert_eq!(DecodeError::Syntax.php_error_code().code(), 4);
    assert_eq!(DecodeError::Depth.php_error_code().code(), 1);
    assert_eq!(DecodeError::Utf16.php_error_code().code(), 10);
    assert_eq!(EncodeError::NonFinite.php_error_code().code(), 7);
    assert_eq!(EncodeError::Depth.php_error_code().code(), 1);
}

#[test]
fn encode_errors_have_php_codes() {
    let infinite = decode("1e999", 512).expect("PHP reads 1e999 as INF");
    assert_eq!(
        encode(&infinite, Options::default()).map_err(|error| error.php_error_code()),
        Err(ErrorCode::InfOrNan)
    );
    let deep = decode(&format!("{}{}", "[".repeat(600), "]".repeat(600)), 1000).expect("decodes");
    assert_eq!(
        encode(&deep, Options::default()).map_err(|error| error.php_error_code()),
        Err(ErrorCode::Depth)
    );
}

#[test]
fn the_error_code_table_is_php_8_4s() {
    let table = [
        (0, "JSON_ERROR_NONE", "No error"),
        (1, "JSON_ERROR_DEPTH", "Maximum stack depth exceeded"),
        (
            2,
            "JSON_ERROR_STATE_MISMATCH",
            "State mismatch (invalid or malformed JSON)",
        ),
        (
            3,
            "JSON_ERROR_CTRL_CHAR",
            "Control character error, possibly incorrectly encoded",
        ),
        (4, "JSON_ERROR_SYNTAX", "Syntax error"),
        (
            5,
            "JSON_ERROR_UTF8",
            "Malformed UTF-8 characters, possibly incorrectly encoded",
        ),
        (6, "JSON_ERROR_RECURSION", "Recursion detected"),
        (
            7,
            "JSON_ERROR_INF_OR_NAN",
            "Inf and NaN cannot be JSON encoded",
        ),
        (8, "JSON_ERROR_UNSUPPORTED_TYPE", "Type is not supported"),
        (
            9,
            "JSON_ERROR_INVALID_PROPERTY_NAME",
            "The decoded property name is invalid",
        ),
        (
            10,
            "JSON_ERROR_UTF16",
            "Single unpaired UTF-16 surrogate in unicode escape",
        ),
        (
            11,
            "JSON_ERROR_NON_BACKED_ENUM",
            "Non-backed enums have no default serialization",
        ),
    ];

    assert_eq!(ErrorCode::ALL.len(), table.len());
    for (code, name, message) in table {
        let error = ErrorCode::from_code(code).expect("defined");
        assert_eq!(error.code(), code);
        assert_eq!(error.constant_name(), name);
        assert_eq!(error.message(), message);
        assert_eq!(error.to_string(), message);
    }
    assert_eq!(ErrorCode::from_code(12), None);
    assert_eq!(ErrorCode::from_code(-1), None);
}

#[test]
fn bigint_as_string_keeps_integer_literals_outside_i64() {
    let options = DecodeOptions {
        bigint_as_string: true,
        ..DecodeOptions::default()
    };
    let big = "[12345678901234567890,-12345678901234567890,1.5e3,5,9223372036854775807,1e30]";
    let Ok(Value::Array(items)) = decode_with(big, options) else {
        panic!("decodes");
    };
    let values: Vec<&Value> = items.iter().map(|(_, value)| value).collect();
    assert_eq!(values[0], &Value::Str("12345678901234567890".to_owned()));
    assert_eq!(values[1], &Value::Str("-12345678901234567890".to_owned()));
    assert_eq!(values[2], &Value::Float(1500.0));
    assert_eq!(values[3], &Value::Int(5));
    assert_eq!(values[4], &Value::Int(i64::MAX));
    assert_eq!(values[5], &Value::Float(1e30));
    // Without the flag the same literal is a float, as before.
    assert_eq!(
        decode("12345678901234567890", 512),
        Ok(Value::Float(1.2345678901234567e19))
    );
    assert_eq!(DecodeOptions::default().depth, 512);
}

#[test]
fn php_flags_round_trip() {
    let default = Options::default();
    assert_eq!(default.php_flags(), 64 | 256);
    assert_eq!(Options::from_php_flags(64 | 256), Ok(default));
    for preserve in [false, true] {
        for escape in [false, true] {
            for pretty in [false, true] {
                let options = Options {
                    preserve_zero_fraction: preserve,
                    escape_unicode: escape,
                    pretty_print: pretty,
                };
                assert_eq!(Options::from_php_flags(options.php_flags()), Ok(options));
            }
        }
    }
    let refused = Options::from_php_flags(0).expect_err("slashes are never escaped");
    assert_eq!(refused.bits, 64);
    // JSON_FORCE_OBJECT (16) is not supported.
    assert_eq!(Options::from_php_flags(64 | 16).unwrap_err().bits, 16);
    assert!(refused.to_string().contains("0x40"));
}
