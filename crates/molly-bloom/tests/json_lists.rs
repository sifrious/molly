// Generated from the PHP classes at e66a8ca62e2d by the molly-queue catalog builder.
// Expected values are PHP outputs; do not edit them by hand.

use molly_bloom::json_lists::{object, object_list, string_list};

const STRING_LIST: &[(&str, &str, bool, &str)] = &[
    ("{\"k\": [\"a\", \"b\"]}", "k", true, "[\"a\",\"b\"]"),
    ("{\"k\": []}", "k", true, "[]"),
    (
        "{\"k\": [\"a\", \"\"]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k[1] must be a non-empty string.",
    ),
    (
        "{\"k\": [\"a\", 1]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k[1] must be a non-empty string.",
    ),
    (
        "{\"k\": {\"0\": \"a\", \"1\": \"b\"}}",
        "k",
        true,
        "[\"a\",\"b\"]",
    ),
    (
        "{\"k\": {\"a\": \"b\"}}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a list of strings.",
    ),
    ("{\"k\": {}}", "k", true, "[]"),
    (
        "{\"k\": null}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a list of strings.",
    ),
    (
        "{\"k\": \"s\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a list of strings.",
    ),
    (
        "{}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a list of strings.",
    ),
    (
        "{\"k\": [{\"a\": 1}, {\"b\": 2}]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k[0] must be a non-empty string.",
    ),
    (
        "{\"k\": [{\"a\": 1}, [1]]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k[0] must be a non-empty string.",
    ),
    (
        "{\"k\": [{}]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k[0] must be a non-empty string.",
    ),
    (
        "{\"k\": [1]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k[0] must be a non-empty string.",
    ),
    (
        "{\"k\": {\"a\": 1}}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a list of strings.",
    ),
    (
        "{\"k\": [1, 2]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k[0] must be a non-empty string.",
    ),
    (
        "{\"k\": {\"1\": \"x\"}}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a list of strings.",
    ),
    (
        "{\"k\": {\"a\": {\"b\": 1}}}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a list of strings.",
    ),
    (
        "{\"k\": [[\"x\"]]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k[0] must be a non-empty string.",
    ),
    ("{\"k\": [\"\\u00e9\"]}", "k", true, "[\"é\"]"),
];

#[test]
fn string_list_matches_php() {
    for (data, key, ok, want) in STRING_LIST {
        let value: serde_json::Value = serde_json::from_str(data).unwrap();
        let got = string_list(&value, key);
        if *ok {
            let want: serde_json::Value = serde_json::from_str(want).unwrap();
            assert_eq!(
                got.map(|v| serde_json::to_value(v).unwrap()),
                Ok(want),
                "{data} {key}"
            );
        } else {
            assert_eq!(
                got.map(|v| serde_json::to_value(v).unwrap()),
                Err(want.to_string()),
                "{data} {key}"
            );
        }
    }
}

const OBJECT_LIST: &[(&str, &str, bool, &str)] = &[
    (
        "{\"k\": [\"a\", \"b\"]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k[0] must be an object.",
    ),
    ("{\"k\": []}", "k", true, "[]"),
    (
        "{\"k\": [\"a\", \"\"]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k[0] must be an object.",
    ),
    (
        "{\"k\": [\"a\", 1]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k[0] must be an object.",
    ),
    (
        "{\"k\": {\"0\": \"a\", \"1\": \"b\"}}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k[0] must be an object.",
    ),
    (
        "{\"k\": {\"a\": \"b\"}}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a list of objects.",
    ),
    ("{\"k\": {}}", "k", true, "[]"),
    (
        "{\"k\": null}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a list of objects.",
    ),
    (
        "{\"k\": \"s\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a list of objects.",
    ),
    (
        "{}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a list of objects.",
    ),
    (
        "{\"k\": [{\"a\": 1}, {\"b\": 2}]}",
        "k",
        true,
        "[{\"a\":1},{\"b\":2}]",
    ),
    (
        "{\"k\": [{\"a\": 1}, [1]]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k[1] must be an object.",
    ),
    (
        "{\"k\": [{}]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k[0] must be an object.",
    ),
    (
        "{\"k\": [1]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k[0] must be an object.",
    ),
    (
        "{\"k\": {\"a\": 1}}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a list of objects.",
    ),
    (
        "{\"k\": [1, 2]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k[0] must be an object.",
    ),
    (
        "{\"k\": {\"1\": \"x\"}}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a list of objects.",
    ),
    (
        "{\"k\": {\"a\": {\"b\": 1}}}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a list of objects.",
    ),
    (
        "{\"k\": [[\"x\"]]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k[0] must be an object.",
    ),
    (
        "{\"k\": [\"\\u00e9\"]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k[0] must be an object.",
    ),
];

#[test]
fn object_list_matches_php() {
    for (data, key, ok, want) in OBJECT_LIST {
        let value: serde_json::Value = serde_json::from_str(data).unwrap();
        let got = object_list(&value, key);
        if *ok {
            let want: serde_json::Value = serde_json::from_str(want).unwrap();
            assert_eq!(
                got.map(|v| serde_json::to_value(v).unwrap()),
                Ok(want),
                "{data} {key}"
            );
        } else {
            assert_eq!(
                got.map(|v| serde_json::to_value(v).unwrap()),
                Err(want.to_string()),
                "{data} {key}"
            );
        }
    }
}

const OBJECT: &[(&str, &str, bool, &str)] = &[
    (
        "{\"k\": [\"a\", \"b\"]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be an object.",
    ),
    ("{\"k\": []}", "k", true, "{}"),
    (
        "{\"k\": [\"a\", \"\"]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be an object.",
    ),
    (
        "{\"k\": [\"a\", 1]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be an object.",
    ),
    (
        "{\"k\": {\"0\": \"a\", \"1\": \"b\"}}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be an object.",
    ),
    ("{\"k\": {\"a\": \"b\"}}", "k", true, "{\"a\":\"b\"}"),
    ("{\"k\": {}}", "k", true, "{}"),
    (
        "{\"k\": null}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be an object.",
    ),
    (
        "{\"k\": \"s\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be an object.",
    ),
    (
        "{}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be an object.",
    ),
    (
        "{\"k\": [{\"a\": 1}, {\"b\": 2}]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be an object.",
    ),
    (
        "{\"k\": [{\"a\": 1}, [1]]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be an object.",
    ),
    (
        "{\"k\": [{}]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be an object.",
    ),
    (
        "{\"k\": [1]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be an object.",
    ),
    ("{\"k\": {\"a\": 1}}", "k", true, "{\"a\":1}"),
    (
        "{\"k\": [1, 2]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be an object.",
    ),
    ("{\"k\": {\"1\": \"x\"}}", "k", true, "{\"1\":\"x\"}"),
    (
        "{\"k\": {\"a\": {\"b\": 1}}}",
        "k",
        true,
        "{\"a\":{\"b\":1}}",
    ),
    (
        "{\"k\": [[\"x\"]]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be an object.",
    ),
    (
        "{\"k\": [\"\\u00e9\"]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be an object.",
    ),
];

#[test]
fn object_matches_php() {
    for (data, key, ok, want) in OBJECT {
        let value: serde_json::Value = serde_json::from_str(data).unwrap();
        let got = object(&value, key);
        if *ok {
            let want: serde_json::Value = serde_json::from_str(want).unwrap();
            assert_eq!(
                got.map(|v| serde_json::to_value(v).unwrap()),
                Ok(want),
                "{data} {key}"
            );
        } else {
            assert_eq!(
                got.map(|v| serde_json::to_value(v).unwrap()),
                Err(want.to_string()),
                "{data} {key}"
            );
        }
    }
}
