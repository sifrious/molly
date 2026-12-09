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
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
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
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_1() {
    assert_eq!(
        to_json(&from_overrides_text("{\"loop\":{\"max_iterations\":5}}").expect("settings"))
            .expect("encodes"),
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":5,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_2() {
    assert_eq!(
        to_json(&from_overrides_text("{\"loop\":[]}").expect("settings")).expect("encodes"),
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_3() {
    assert_eq!(
        to_json(&from_overrides_text("{\"loop\":{}}").expect("settings")).expect("encodes"),
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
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
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":\"qwen2.5-coder:7b\",\"extra\":true},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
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
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"stop\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_6() {
    assert_eq!(
        to_json(&from_overrides_text("{\"new_section\":{\"a\":1}}").expect("settings"))
            .expect("encodes"),
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8},\"new_section\":{\"a\":1}}"
    );
}

#[test]
fn php_case_7() {
    assert_eq!(
        to_json(&from_overrides_text("{\"loop\":\"flat\"}").expect("settings")).expect("encodes"),
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":\"flat\",\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_8() {
    assert_eq!(
        to_json(&from_overrides_text("{\"usage\":[\"x\",\"y\"]}").expect("settings"))
            .expect("encodes"),
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8,\"0\":\"x\",\"1\":\"y\"}}"
    );
}

#[test]
fn php_case_9() {
    assert_eq!(
        to_json(&from_overrides_text("{\"runtime\":{\"model\":{}}}").expect("settings"))
            .expect("encodes"),
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":[]},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_10() {
    assert_eq!(
        to_json(&from_overrides_text("{\"knowledge_sources\":{\"laravel_graph\":false},\"graph_storage\":{\"project_database\":null}}").expect("settings")).expect("encodes"),
        "{\"graph_storage\":{\"project_database\":null,\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":false,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

/// Gage's QA table for #195: the added or changed part of PHP's `fromArray` for each override.
#[test]
fn qa_cases_match_php() {
    let cases = [
        (r#"{"runtime":{"model":{"0":"a"}}}"#, r#""model":["a"]"#),
        (r#"{"new":{"0":{"0":1}}}"#, r#""new":[[1]]"#),
        (r#"[{"0":{}}]"#, r#""0":[[]]"#),
        (r#"{"loop":{"0":[],"1":[]}}"#, r#","0":[],"1":[]"#),
        (r#"{"a":1.0}"#, r#""a":1}"#),
        (r#"{"a":0.0}"#, r#""a":0}"#),
        (r#"{"a":-0}"#, r#""a":0}"#),
        (r#"{"a":-0.0}"#, r#""a":-0}"#),
        (r#"{"a":1e16}"#, r#""a":10000000000000000}"#),
        (r#"{"a":1e-7}"#, r#""a":1.0e-7}"#),
        (r#"{"a":1e25}"#, r#""a":1.0e+25}"#),
        (r#"{"a":1.0e+25}"#, r#""a":1.0e+25}"#),
        (
            r#"{"a":9223372036854775808}"#,
            r#""a":9.223372036854776e+18}"#,
        ),
    ];
    for (input, expected) in cases {
        let json = to_json(&from_overrides_text(input).expect("settings")).expect("encodes");
        assert!(json.contains(expected), "{input}: {expected} not in {json}");
    }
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
