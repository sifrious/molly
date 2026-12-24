// Generated from the PHP classes at e66a8ca62e2d by the molly-queue catalog builder.
// Expected values are PHP outputs; do not edit them by hand.

use molly_bloom::json_ids::{assert_uuid, optional_uuid, relative_path, uuid};

const UUID: &[(&str, &str, bool, &str)] = &[
    (
        "{\"k\": \"0f8fad5b-d9cb-469f-a165-70867728950e\"}",
        "k",
        true,
        "\"0f8fad5b-d9cb-469f-a165-70867728950e\"",
    ),
    (
        "{\"k\": \"0F8FAD5B-D9CB-469F-A165-70867728950E\"}",
        "k",
        true,
        "\"0f8fad5b-d9cb-469f-a165-70867728950e\"",
    ),
    (
        "{\"k\": \"not-a-uuid\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a UUID.",
    ),
    (
        "{\"k\": \"0f8fad5b-d9cb-469f-a165-70867728950e\\n\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a UUID.",
    ),
    (
        "{\"k\": \" 0f8fad5b-d9cb-469f-a165-70867728950e\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a UUID.",
    ),
    (
        "{\"k\": \"0f8fad5b-d9cb-469f-a165-70867728950\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a UUID.",
    ),
    (
        "{\"k\": \"0f8fad5bd9cb469fa16570867728950e\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a UUID.",
    ),
    (
        "{\"k\": \"\"}",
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
        "{\"k\": \"ZZZZZZZZ-d9cb-469f-a165-70867728950e\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a UUID.",
    ),
];

#[test]
fn uuid_matches_php() {
    for (data, key, ok, want) in UUID {
        let value: serde_json::Value = serde_json::from_str(data).unwrap();
        let got = uuid(&value, key);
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

const OPTIONAL_UUID: &[(&str, &str, bool, &str)] = &[
    (
        "{\"k\": \"0f8fad5b-d9cb-469f-a165-70867728950e\"}",
        "k",
        true,
        "\"0f8fad5b-d9cb-469f-a165-70867728950e\"",
    ),
    (
        "{\"k\": \"0F8FAD5B-D9CB-469F-A165-70867728950E\"}",
        "k",
        true,
        "\"0f8fad5b-d9cb-469f-a165-70867728950e\"",
    ),
    (
        "{\"k\": \"not-a-uuid\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a UUID.",
    ),
    (
        "{\"k\": \"0f8fad5b-d9cb-469f-a165-70867728950e\\n\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a UUID.",
    ),
    (
        "{\"k\": \" 0f8fad5b-d9cb-469f-a165-70867728950e\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a UUID.",
    ),
    (
        "{\"k\": \"0f8fad5b-d9cb-469f-a165-70867728950\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a UUID.",
    ),
    (
        "{\"k\": \"0f8fad5bd9cb469fa16570867728950e\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a UUID.",
    ),
    (
        "{\"k\": \"\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string or null.",
    ),
    (
        "{\"k\": 5}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a non-empty string or null.",
    ),
    ("{\"k\": null}", "k", true, "null"),
    ("{}", "k", true, "null"),
    (
        "{\"k\": \"ZZZZZZZZ-d9cb-469f-a165-70867728950e\"}",
        "k",
        false,
        "CONTRACT_FIELD_INVALID: k must be a UUID.",
    ),
];

#[test]
fn optional_uuid_matches_php() {
    for (data, key, ok, want) in OPTIONAL_UUID {
        let value: serde_json::Value = serde_json::from_str(data).unwrap();
        let got = optional_uuid(&value, key);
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

const PATHS: &[(&str, bool, &str)] = &[
    ("a", true, "a"),
    ("a/b", true, "a/b"),
    ("a/b.c", true, "a/b.c"),
    (".hidden", true, ".hidden"),
    ("..a", true, "..a"),
    ("é/ü", true, "é/ü"),
    (
        "/a",
        false,
        "CONTRACT_FIELD_INVALID: f must be a relative path.",
    ),
    (
        " a",
        false,
        "CONTRACT_FIELD_INVALID: f must be a relative path.",
    ),
    (
        "a ",
        false,
        "CONTRACT_FIELD_INVALID: f must be a relative path.",
    ),
    (
        "a\\b",
        false,
        "CONTRACT_FIELD_INVALID: f must be a relative path.",
    ),
    (
        "a\u{0}b",
        false,
        "CONTRACT_FIELD_INVALID: f must be a relative path.",
    ),
    (
        "a//b",
        false,
        "CONTRACT_FIELD_INVALID: f must be a relative path.",
    ),
    (
        "./a",
        false,
        "CONTRACT_FIELD_INVALID: f must be a relative path.",
    ),
    (
        "a/..",
        false,
        "CONTRACT_FIELD_INVALID: f must be a relative path.",
    ),
    (
        "a/./b",
        false,
        "CONTRACT_FIELD_INVALID: f must be a relative path.",
    ),
    (
        "",
        false,
        "CONTRACT_FIELD_INVALID: f must be a relative path.",
    ),
    (
        "a/",
        false,
        "CONTRACT_FIELD_INVALID: f must be a relative path.",
    ),
    (
        "a\n",
        false,
        "CONTRACT_FIELD_INVALID: f must be a relative path.",
    ),
    (
        "\ta",
        false,
        "CONTRACT_FIELD_INVALID: f must be a relative path.",
    ),
    (
        "../a",
        false,
        "CONTRACT_FIELD_INVALID: f must be a relative path.",
    ),
    (
        ".",
        false,
        "CONTRACT_FIELD_INVALID: f must be a relative path.",
    ),
    (
        "..",
        false,
        "CONTRACT_FIELD_INVALID: f must be a relative path.",
    ),
];

const UUIDS: &[(&str, bool, &str)] = &[
    (
        "0f8fad5b-d9cb-469f-a165-70867728950e",
        true,
        "0f8fad5b-d9cb-469f-a165-70867728950e",
    ),
    (
        "0F8FAD5B-D9CB-469F-A165-70867728950E",
        true,
        "0f8fad5b-d9cb-469f-a165-70867728950e",
    ),
    (
        "not-a-uuid",
        false,
        "CONTRACT_FIELD_INVALID: f must be a UUID.",
    ),
    (
        "0f8fad5b-d9cb-469f-a165-70867728950e\n",
        false,
        "CONTRACT_FIELD_INVALID: f must be a UUID.",
    ),
    (
        "0f8fad5b-d9cb-469f-a165-70867728950",
        false,
        "CONTRACT_FIELD_INVALID: f must be a UUID.",
    ),
    (
        "0f8fad5b-d9cb-469f-a165-70867728950e0",
        false,
        "CONTRACT_FIELD_INVALID: f must be a UUID.",
    ),
    (
        "0F8FAD5BD9CB469FA16570867728950E",
        false,
        "CONTRACT_FIELD_INVALID: f must be a UUID.",
    ),
    (
        "gf8fad5b-d9cb-469f-a165-70867728950e",
        false,
        "CONTRACT_FIELD_INVALID: f must be a UUID.",
    ),
    ("", false, "CONTRACT_FIELD_INVALID: f must be a UUID."),
];

#[test]
fn relative_path_matches_php() {
    for (path, ok, want) in PATHS {
        let got = relative_path(path, "f");
        assert_eq!(
            got,
            if *ok {
                Ok(want.to_string())
            } else {
                Err(want.to_string())
            },
            "{path:?}"
        );
    }
}

#[test]
fn assert_uuid_matches_php() {
    for (value, ok, want) in UUIDS {
        let got = assert_uuid(value, "f");
        assert_eq!(
            got,
            if *ok {
                Ok(want.to_string())
            } else {
                Err(want.to_string())
            },
            "{value:?}"
        );
    }
}
