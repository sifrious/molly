// Generated from the PHP classes at e66a8ca62e2d by the molly-queue catalog builder.
// Expected values are PHP outputs; do not edit them by hand.

use molly_bloom::json_scalars::{boolean, integer, optional_string, string};

const STRING: &[(&str, &str, bool, &str)] = &[
    ("{\"k\": \"v\"}", "k", true, "\"v\""),
    (
        "{\"k\": \"\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string.",
    ),
    (
        "{\"k\": null}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string.",
    ),
    (
        "{}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string.",
    ),
    (
        "{\"k\": 5}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string.",
    ),
    (
        "{\"k\": true}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string.",
    ),
    (
        "{\"k\": false}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string.",
    ),
    (
        "{\"k\": [\"a\"]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string.",
    ),
    (
        "{\"k\": 0}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string.",
    ),
    ("{\"k\": \"0\"}", "k", true, "\"0\""),
    (
        "{\"k\": 1.0}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string.",
    ),
    (
        "{\"k\": -3}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string.",
    ),
    (
        "{\"k\": 9223372036854775807}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string.",
    ),
    (
        "{\"k\": 9223372036854775808}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string.",
    ),
    (
        "{\"k\": {}}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string.",
    ),
    ("{\"k\": \"\\u00e9\"}", "k", true, "\"é\""),
    ("{\"k\": \"x\\n\"}", "k", true, "\"x\\n\""),
    (
        "{\"other\":\"x\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string.",
    ),
];

#[test]
fn string_matches_php() {
    for (data, key, ok, want) in STRING {
        let value: serde_json::Value = serde_json::from_str(data).unwrap();
        let got = string(&value, key);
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

const OPTIONAL_STRING: &[(&str, &str, bool, &str)] = &[
    ("{\"k\": \"v\"}", "k", true, "\"v\""),
    (
        "{\"k\": \"\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string or null.",
    ),
    ("{\"k\": null}", "k", true, "null"),
    ("{}", "k", true, "null"),
    (
        "{\"k\": 5}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string or null.",
    ),
    (
        "{\"k\": true}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string or null.",
    ),
    (
        "{\"k\": false}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string or null.",
    ),
    (
        "{\"k\": [\"a\"]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string or null.",
    ),
    (
        "{\"k\": 0}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string or null.",
    ),
    ("{\"k\": \"0\"}", "k", true, "\"0\""),
    (
        "{\"k\": 1.0}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string or null.",
    ),
    (
        "{\"k\": -3}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string or null.",
    ),
    (
        "{\"k\": 9223372036854775807}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string or null.",
    ),
    (
        "{\"k\": 9223372036854775808}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string or null.",
    ),
    (
        "{\"k\": {}}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string or null.",
    ),
    ("{\"k\": \"\\u00e9\"}", "k", true, "\"é\""),
    ("{\"k\": \"x\\n\"}", "k", true, "\"x\\n\""),
    ("{\"other\":\"x\"}", "k", true, "null"),
];

#[test]
fn optional_string_matches_php() {
    for (data, key, ok, want) in OPTIONAL_STRING {
        let value: serde_json::Value = serde_json::from_str(data).unwrap();
        let got = optional_string(&value, key);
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

const BOOLEAN: &[(&str, &str, bool, &str)] = &[
    (
        "{\"k\": \"v\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a boolean.",
    ),
    (
        "{\"k\": \"\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a boolean.",
    ),
    (
        "{\"k\": null}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a boolean.",
    ),
    (
        "{}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a boolean.",
    ),
    (
        "{\"k\": 5}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a boolean.",
    ),
    ("{\"k\": true}", "k", true, "true"),
    ("{\"k\": false}", "k", true, "false"),
    (
        "{\"k\": [\"a\"]}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a boolean.",
    ),
    (
        "{\"k\": 0}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a boolean.",
    ),
    (
        "{\"k\": \"0\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a boolean.",
    ),
    (
        "{\"k\": 1.0}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a boolean.",
    ),
    (
        "{\"k\": -3}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a boolean.",
    ),
    (
        "{\"k\": 9223372036854775807}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a boolean.",
    ),
    (
        "{\"k\": 9223372036854775808}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a boolean.",
    ),
    (
        "{\"k\": {}}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a boolean.",
    ),
    (
        "{\"k\": \"\\u00e9\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a boolean.",
    ),
    (
        "{\"k\": \"x\\n\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a boolean.",
    ),
];

#[test]
fn boolean_matches_php() {
    for (data, key, ok, want) in BOOLEAN {
        let value: serde_json::Value = serde_json::from_str(data).unwrap();
        let got = boolean(&value, key);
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

/// The data, the key, the range, whether PHP accepts it, and its result or message.
type IntegerCase = (&'static str, &'static str, (i64, i64), bool, &'static str);

const INTEGER: &[IntegerCase] = &[
    ("{\"k\": 5}", "k", (0, 10), true, "5"),
    ("{\"k\": 0}", "k", (0, 10), true, "0"),
    ("{\"k\": 10}", "k", (0, 10), true, "10"),
    (
        "{\"k\": 11}",
        "k",
        (0, 10),
        false,
        "CONTRACT_FIELD_INVALID: k must be between 0 and 10.",
    ),
    (
        "{\"k\": -1}",
        "k",
        (0, 10),
        false,
        "CONTRACT_FIELD_INVALID: k must be between 0 and 10.",
    ),
    (
        "{\"k\": \"5\"}",
        "k",
        (0, 10),
        false,
        "CONTRACT_FIELD_INVALID: k must be an integer.",
    ),
    (
        "{\"k\": 5.0}",
        "k",
        (0, 10),
        false,
        "CONTRACT_FIELD_INVALID: k must be an integer.",
    ),
    (
        "{\"k\": null}",
        "k",
        (0, 10),
        false,
        "CONTRACT_FIELD_INVALID: k must be an integer.",
    ),
    (
        "{\"k\": true}",
        "k",
        (0, 10),
        false,
        "CONTRACT_FIELD_INVALID: k must be an integer.",
    ),
    (
        "{\"k\": 9223372036854775807}",
        "k",
        (0, 10),
        false,
        "CONTRACT_FIELD_INVALID: k must be between 0 and 10.",
    ),
    (
        "{}",
        "k",
        (0, 10),
        false,
        "CONTRACT_FIELD_INVALID: k must be an integer.",
    ),
    ("{\"k\": -5}", "k", (-5, 5), true, "-5"),
    (
        "{\"k\": 6}",
        "k",
        (-5, 5),
        false,
        "CONTRACT_FIELD_INVALID: k must be between -5 and 5.",
    ),
];

#[test]
fn integer_matches_php() {
    for (data, key, (min, max), ok, want) in INTEGER {
        let value: serde_json::Value = serde_json::from_str(data).unwrap();
        let got = integer(&value, key, *min, *max);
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
