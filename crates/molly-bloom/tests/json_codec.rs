// Generated from the PHP classes at e66a8ca62e2d by the molly-queue catalog builder.
// Expected values are PHP outputs; do not edit them by hand.

use molly_bloom::json_codec::{decode, encode, require_schema};

const DECODE: &[(&str, bool, &str)] = &[
    ("{\"a\":1}", true, "{\"a\":1}"),
    (
        "[]",
        false,
        "CONTRACT_JSON_INVALID: A contract document must be a JSON object.",
    ),
    (
        "{}",
        false,
        "CONTRACT_JSON_INVALID: A contract document must be a JSON object.",
    ),
    (
        "[1]",
        false,
        "CONTRACT_JSON_INVALID: A contract document must be a JSON object.",
    ),
    (
        "\"s\"",
        false,
        "CONTRACT_JSON_INVALID: A contract document must be a JSON object.",
    ),
    (
        "5",
        false,
        "CONTRACT_JSON_INVALID: A contract document must be a JSON object.",
    ),
    (
        "null",
        false,
        "CONTRACT_JSON_INVALID: A contract document must be a JSON object.",
    ),
    (
        "true",
        false,
        "CONTRACT_JSON_INVALID: A contract document must be a JSON object.",
    ),
    ("", false, "Syntax error"),
    ("{", false, "Syntax error"),
    ("{\"a\":1,\"a\":2}", true, "{\"a\":2}"),
    (
        "{\"0\":1}",
        false,
        "CONTRACT_JSON_INVALID: A contract document must be a JSON object.",
    ),
    ("{\"1\":1}", true, "{\"1\":1}"),
    ("{\"a\":{\"b\":[]}}", true, "{\"a\":{\"b\":[]}}"),
    (" {\"a\":1} ", true, "{\"a\":1}"),
    ("{\"a\":1}x", false, "Syntax error"),
    ("{\"a\":\"\\u00e9\"}", true, "{\"a\":\"é\"}"),
    ("{\"b\":2,\"a\":1}", true, "{\"b\":2,\"a\":1}"),
    (
        "{\"0\":1,\"1\":2}",
        false,
        "CONTRACT_JSON_INVALID: A contract document must be a JSON object.",
    ),
    ("{\"1\":1,\"0\":2}", true, "{\"1\":1,\"0\":2}"),
];

const ENCODE: &[(&str, &str)] = &[
    ("{\"a\":\"é/x\"}", "{\"a\":\"\\u00e9/x\"}"),
    ("{\"a\":\"🚀\"}", "{\"a\":\"\\ud83d\\ude80\"}"),
    ("{\"a\":1.5}", "{\"a\":1.5}"),
    ("{\"a\":[]}", "{\"a\":[]}"),
    ("{\"a\":[1,2,{\"b\":\"c\"}]}", "{\"a\":[1,2,{\"b\":\"c\"}]}"),
    ("{\"a\":\"<>&'\\\"\"}", "{\"a\":\"<>&'\\\"\"}"),
    ("{\"b\":1,\"a\":2}", "{\"b\":1,\"a\":2}"),
    (
        "{\"a\":\"\\u007f\\u0001\\n\\t\"}",
        "{\"a\":\"\u{7f}\\u0001\\n\\t\"}",
    ),
    (
        "{\"a\":null,\"b\":true,\"c\":false}",
        "{\"a\":null,\"b\":true,\"c\":false}",
    ),
    (
        "{\"a\":-0.5,\"b\":12345678901,\"c\":1e2}",
        "{\"a\":-0.5,\"b\":12345678901,\"c\":100}",
    ),
    ("{\"é\":\"日本\"}", "{\"\\u00e9\":\"\\u65e5\\u672c\"}"),
    ("{\"a\":\"\\u2028\"}", "{\"a\":\"\\u2028\"}"),
    ("{\"a\":\"x\\\\y\"}", "{\"a\":\"x\\\\y\"}"),
];

const SCHEMA: &[(&str, &str, bool, &str)] = &[
    ("{\"schema\":\"x\"}", "x", true, "true"),
    (
        "{\"schema\":\"y\"}",
        "x",
        false,
        "CONTRACT_SCHEMA_INVALID: Expected x.",
    ),
    ("{}", "x", false, "CONTRACT_SCHEMA_INVALID: Expected x."),
    (
        "{\"schema\":5}",
        "x",
        false,
        "CONTRACT_SCHEMA_INVALID: Expected x.",
    ),
    (
        "{\"schema\":null}",
        "x",
        false,
        "CONTRACT_SCHEMA_INVALID: Expected x.",
    ),
    (
        "{\"schema\":\"X\"}",
        "x",
        false,
        "CONTRACT_SCHEMA_INVALID: Expected x.",
    ),
];

#[test]
fn decode_matches_php() {
    for (json, ok, want) in DECODE {
        let got = decode(json);
        if *ok {
            let want: serde_json::Value = serde_json::from_str(want).unwrap();
            assert_eq!(got, Ok(want), "{json:?}");
        } else {
            assert_eq!(got, Err(want.to_string()), "{json:?}");
        }
    }
}

#[test]
fn encode_matches_php() {
    for (json, want) in ENCODE {
        let value: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(encode(&value), *want, "{json}");
    }
}

#[test]
fn require_schema_matches_php() {
    for (data, schema, ok, want) in SCHEMA {
        let value: serde_json::Value = serde_json::from_str(data).unwrap();
        let got = require_schema(&value, schema);
        if *ok {
            assert_eq!(got, Ok(()), "{data} {schema}");
        } else {
            assert_eq!(got, Err(want.to_string()), "{data} {schema}");
        }
    }
}
