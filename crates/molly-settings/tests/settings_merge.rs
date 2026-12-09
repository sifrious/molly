//! `defaults`, `merge` and `from_overrides` against `MollySettings` on main. Each expected string
//! is `json_encode(MollySettings::fromArray(json_decode($input, true))->toArray(), JSON_UNESCAPED_SLASHES)`
//! from PHP (Dec 8, 2026).

use molly_settings::{SCHEMA_VERSION, defaults, from_overrides, merge};
use serde_json::{Value, json};

#[test]
fn schema_version_matches_php() {
    assert_eq!(SCHEMA_VERSION, 1);
}

#[test]
fn defaults_match_php() {
    assert_eq!(
        serde_json::to_string(&defaults()).expect("serializes"),
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn scalar_overrides_leave_base_unchanged() {
    let base = defaults();
    assert_eq!(merge(&base, &json!(null)), base);
    assert_eq!(merge(&base, &json!("loop")), base);
}

#[test]
fn php_case_0() {
    let overrides: Value = serde_json::from_str("{}").expect("valid JSON");
    assert_eq!(
        serde_json::to_string(&from_overrides(&overrides)).expect("serializes"),
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_1() {
    let overrides: Value =
        serde_json::from_str("{\"loop\":{\"max_iterations\":5}}").expect("valid JSON");
    assert_eq!(
        serde_json::to_string(&from_overrides(&overrides)).expect("serializes"),
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":5,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_2() {
    let overrides: Value = serde_json::from_str("{\"loop\":[]}").expect("valid JSON");
    assert_eq!(
        serde_json::to_string(&from_overrides(&overrides)).expect("serializes"),
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_3() {
    let overrides: Value = serde_json::from_str("{\"loop\":{}}").expect("valid JSON");
    assert_eq!(
        serde_json::to_string(&from_overrides(&overrides)).expect("serializes"),
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_4() {
    let overrides: Value =
        serde_json::from_str("{\"runtime\":{\"model\":\"qwen2.5-coder:7b\",\"extra\":true}}")
            .expect("valid JSON");
    assert_eq!(
        serde_json::to_string(&from_overrides(&overrides)).expect("serializes"),
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":\"qwen2.5-coder:7b\",\"extra\":true},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_5() {
    let overrides: Value =
        serde_json::from_str("{\"verification\":{\"actions\":{\"pest\":\"stop\"}}}")
            .expect("valid JSON");
    assert_eq!(
        serde_json::to_string(&from_overrides(&overrides)).expect("serializes"),
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"stop\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_6() {
    let overrides: Value = serde_json::from_str("{\"new_section\":{\"a\":1}}").expect("valid JSON");
    assert_eq!(
        serde_json::to_string(&from_overrides(&overrides)).expect("serializes"),
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8},\"new_section\":{\"a\":1}}"
    );
}

#[test]
fn php_case_7() {
    let overrides: Value = serde_json::from_str("{\"loop\":\"flat\"}").expect("valid JSON");
    assert_eq!(
        serde_json::to_string(&from_overrides(&overrides)).expect("serializes"),
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":\"flat\",\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_8() {
    let overrides: Value = serde_json::from_str("{\"usage\":[\"x\",\"y\"]}").expect("valid JSON");
    assert_eq!(
        serde_json::to_string(&from_overrides(&overrides)).expect("serializes"),
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8,\"0\":\"x\",\"1\":\"y\"}}"
    );
}

#[test]
fn php_case_9() {
    let overrides: Value =
        serde_json::from_str("{\"runtime\":{\"model\":{}}}").expect("valid JSON");
    assert_eq!(
        serde_json::to_string(&from_overrides(&overrides)).expect("serializes"),
        "{\"graph_storage\":{\"project_database\":\".molly/knowledge.sqlite\",\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":[]},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":true,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}

#[test]
fn php_case_10() {
    let overrides: Value = serde_json::from_str("{\"knowledge_sources\":{\"laravel_graph\":false},\"graph_storage\":{\"project_database\":null}}").expect("valid JSON");
    assert_eq!(
        serde_json::to_string(&from_overrides(&overrides)).expect("serializes"),
        "{\"graph_storage\":{\"project_database\":null,\"exact_version_cache\":\"~/.molly/graph-cache\"},\"runtime\":{\"agent\":\"ollama\",\"model\":null},\"loop\":{\"max_iterations\":3,\"timeout_seconds\":180,\"test_timeout_seconds\":120,\"retry_limit\":3,\"continuation\":\"retry_on_verification_failure\"},\"stop_success\":{\"stop_on_user_request\":true,\"success_requires_pest\":true,\"success_requires_tarpit\":true},\"verification\":{\"pest\":\"required\",\"tarpit\":\"required\",\"parallel_join\":\"required\",\"actions\":{\"pest\":\"retry\",\"tarpit\":\"retry\",\"parallel_join\":\"retry\"}},\"knowledge_sources\":{\"laravel_graph\":false,\"dependency_graphs\":true,\"project_graph\":true,\"cloud_conversation_ingest\":false},\"usage\":{\"allow_metered\":false,\"claude_code_dir\":null,\"local_min_free_gb\":8}}"
    );
}
