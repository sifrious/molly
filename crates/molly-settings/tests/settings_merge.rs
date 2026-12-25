//! `defaults`, `merge` and `from_overrides` against `MollySettings` on main. Each expected string
//! is `json_encode(MollySettings::fromArray(json_decode($input, true))->toArray(), JSON_UNESCAPED_SLASHES)`
//! from PHP (Dec 8, 2026).

use molly_phpjson::Array;
use molly_settings::{
    SCHEMA_VERSION, defaults, from_overrides_text, merge, to_json, to_pretty_json,
};

#[test]
fn schema_version_matches_php() {
    assert_eq!(SCHEMA_VERSION, 1);
}

#[test]
fn defaults_match_php() {
    assert_eq!(
        to_json(&defaults()).expect("encodes"),
        "{\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn empty_overrides_leave_base_unchanged() {
    let base = defaults();
    assert_eq!(merge(&base, &Array::new()), base);
}

#[test]
fn php_case_0() {
    assert_eq!(
        to_json(&from_overrides_text("{}").expect("settings")).expect("encodes"),
        "{\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_1() {
    assert_eq!(
        to_json(&from_overrides_text("{\"loop\":{\"max_iterations\":5}}").expect("settings"))
            .expect("encodes"),
        "{\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":5,\"timeout_seconds\":180,\"test_timeout_seconds\":120},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_2() {
    assert_eq!(
        to_json(&from_overrides_text("{\"loop\":[]}").expect("settings")).expect("encodes"),
        "{\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_3() {
    assert_eq!(
        to_json(&from_overrides_text("{\"loop\":{}}").expect("settings")).expect("encodes"),
        "{\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_4() {
    assert_eq!(
        to_json(
            &from_overrides_text("{\"runtime\":{\"model\":\"qwen2.5-coder:7b\",\"extra\":true}}")
                .expect("settings")
        )
        .expect("encodes"),
        "{\"runtime\":{\"agent\":\"ollama\",\"model\":\"qwen2.5-coder:7b\"},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_5() {
    assert_eq!(
        to_json(
            &from_overrides_text("{\"verification\":{\"actions\":{\"pest\":\"stop\"}}}")
                .expect("settings")
        )
        .expect("encodes"),
        "{\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_6() {
    assert_eq!(
        to_json(&from_overrides_text("{\"new_section\":{\"a\":1}}").expect("settings"))
            .expect("encodes"),
        "{\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_7() {
    assert_eq!(
        to_json(&from_overrides_text("{\"loop\":\"flat\"}").expect("settings")).expect("encodes"),
        "{\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":\"flat\",\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_8() {
    assert_eq!(
        to_json(&from_overrides_text("{\"usage\":[\"x\",\"y\"]}").expect("settings"))
            .expect("encodes"),
        "{\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_9() {
    assert_eq!(
        to_json(&from_overrides_text("{\"runtime\":{\"model\":{}}}").expect("settings"))
            .expect("encodes"),
        "{\"runtime\":{\"agent\":\"ollama\",\"model\":[]},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_10() {
    assert_eq!(
        to_json(&from_overrides_text("{\"knowledge_sources\":{\"laravel_graph\":false},\"graph_storage\":{\"project_database\":null}}").expect("settings")).expect("encodes"),
        "{\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

/// Gage's QA table for #195: the changed part of PHP's `fromArray` for each override.
#[test]
fn qa_cases_match_php() {
    let cases = [
        (r#"{"runtime":{"model":{"0":"a"}}}"#, r#""model":["a"]"#),
        (
            r#"{"usage":{"claude_code_dir":{"0":{"0":1}}}}"#,
            r#""claude_code_dir":[[1]]"#,
        ),
        (r#"{"runtime":{"model":1.0}}"#, r#""model":1}"#),
        (r#"{"runtime":{"model":0.0}}"#, r#""model":0}"#),
        (r#"{"runtime":{"model":-0}}"#, r#""model":0}"#),
        (r#"{"runtime":{"model":-0.0}}"#, r#""model":-0}"#),
        (
            r#"{"runtime":{"model":1e16}}"#,
            r#""model":10000000000000000}"#,
        ),
        (r#"{"runtime":{"model":1e-7}}"#, r#""model":1.0e-7}"#),
        (r#"{"runtime":{"model":1e25}}"#, r#""model":1.0e+25}"#),
        (r#"{"runtime":{"model":1.0e+25}}"#, r#""model":1.0e+25}"#),
        (
            r#"{"runtime":{"model":9223372036854775808}}"#,
            r#""model":9.223372036854776e+18}"#,
        ),
    ];
    for (input, expected) in cases {
        let json = to_json(&from_overrides_text(input).expect("settings")).expect("encodes");
        assert!(json.contains(expected), "{input}: {expected} not in {json}");
    }
}

/// `MollySettings::fromArray` keeps only the keys in `DEFAULTS`, at every level.
#[test]
fn keys_that_are_not_settings_are_dropped() {
    for input in [
        r#"{"graph_storage":{"project_database":"x"},"loop":{"retry_limit":9}}"#,
        r#"{"a":1.0}"#,
        r#"[{"0":{}}]"#,
        r#"{"loop":{"0":[],"1":[]}}"#,
        r#"{"usage":{"allow_metered":false,"extra":{"0":1}}}"#,
    ] {
        assert_eq!(
            from_overrides_text(input).expect("settings"),
            defaults(),
            "{input}"
        );
    }
}

/// The filter belongs to `from_overrides`. `merge` alone keeps an unknown key, as PHP's does.
#[test]
fn merge_keeps_a_key_the_base_does_not_have() {
    let molly_phpjson::Value::Array(extra) =
        molly_phpjson::decode(r#"{"loop":{"retry_limit":9}}"#, 512).expect("decodes")
    else {
        panic!("an object decodes to an array");
    };
    let json = to_json(&merge(&defaults(), &extra)).expect("encodes");
    assert!(
        json.contains(r#""test_timeout_seconds":120,"retry_limit":9"#),
        "{json}"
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

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\r', "\\r")
        .replace('\n', "\\n")
}

/// Every line of `settings_goldens.tsv` is PHP's own `MollySettings::fromArray` output.
#[test]
fn settings_match_php_on_every_golden() {
    let goldens = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/settings_goldens.tsv"),
    )
    .expect("settings_goldens.tsv");
    let mut failures = Vec::new();
    let mut checked = 0;

    for line in goldens.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        assert_eq!(fields.len(), 3, "malformed golden line: {line:?}");
        checked += 1;
        let (compact, pretty) = match from_overrides_text(&unescape(fields[0])) {
            Ok(settings) => (
                escape(&to_json(&settings).unwrap_or_else(|_| "ERR".to_owned())),
                escape(&to_pretty_json(&settings).unwrap_or_else(|_| "ERR".to_owned())),
            ),
            Err(_) => ("ERR".to_owned(), "ERR".to_owned()),
        };
        if compact != fields[1] || pretty != fields[2] {
            failures.push(format!(
                "{}\n  php:  {}\n  rust: {compact}",
                fields[0], fields[1]
            ));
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
    assert!(checked > 10000, "only {checked} goldens");
}

#[test]
fn claude_code_dir_is_a_non_empty_string_or_none() {
    use molly_settings::claude_code_dir;
    for text in ["\"\"", "null", "5", "true", "[]"] {
        let settings =
            from_overrides_text(&format!("{{\"usage\":{{\"claude_code_dir\":{text}}}}}"))
                .expect("settings");
        assert_eq!(claude_code_dir(&settings), None, "{text}");
    }
    assert_eq!(claude_code_dir(&Array::new()), None);
}

#[test]
fn only_json_true_allows_metered_use() {
    use molly_settings::allow_metered;
    for value in [
        "\"true\"", "1", "\"1\"", "\"\"", "0", "false", "null", "[]", "[true]",
    ] {
        let settings = from_overrides_text(&format!("{{\"usage\":{{\"allow_metered\":{value}}}}}"))
            .expect("settings");
        assert!(!allow_metered(&settings), "{value}");
    }
    for usage in ["\"yes\"", "true", "1", "null"] {
        let settings = from_overrides_text(&format!("{{\"usage\":{usage}}}")).expect("settings");
        assert!(!allow_metered(&settings), "usage: {usage}");
    }
    assert!(allow_metered(
        &from_overrides_text("{\"usage\":{\"allow_metered\":true}}").expect("settings")
    ));
}
