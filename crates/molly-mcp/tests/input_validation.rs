//! The per-tool validators and `input_schema` agree with what the server lists and enforces.

use molly_mcp::connections_input::validate_connections;
use molly_mcp::guide_input::validate_guide;
use molly_mcp::knowledge_input::validate_knowledge;
use molly_mcp::plan_input::validate_plan;
use molly_mcp::tool_descriptors::input_schema;
use molly_mcp::verify_input::validate_verify;
use serde_json::{Value, json};

fn listed_schema(tool: &str) -> String {
    let catalog: Value = serde_json::from_str(include_str!("../src/php_catalog.json")).unwrap();
    let entry = catalog["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == tool)
        .unwrap();
    serde_json::to_string(&entry["inputSchema"]).unwrap()
}

#[test]
fn input_schemas_keep_php_key_order() {
    let guide = input_schema("guide").unwrap();
    assert!(guide.starts_with(
        r#"{"properties":{"operation":{"enum":["graph","source"],"type":"string"},"id":"#
    ));
    assert!(guide.ends_with(r#""type":"object","required":["operation"]}"#));
    assert_eq!(guide, listed_schema("molly_guide"));
    assert_eq!(
        input_schema("connections").unwrap(),
        listed_schema("molly_connections")
    );
    assert_eq!(
        input_schema("knowledge").unwrap(),
        listed_schema("molly_knowledge")
    );
    assert_eq!(input_schema("task"), None);
}

#[test]
fn guide_failures_use_laravel_rule_names() {
    assert_eq!(validate_guide(&json!({"operation": "graph"})), Ok(()));
    assert_eq!(
        validate_guide(&json!({})),
        Err(vec!["operation:Required".to_owned()])
    );
    assert_eq!(
        validate_guide(&json!({"operation": "other"})),
        Err(vec!["operation:In".to_owned()])
    );
    assert_eq!(
        validate_guide(&json!({"operation": "source"})),
        Err(vec!["id:RequiredIf".to_owned()])
    );
    assert_eq!(
        validate_guide(&json!({"operation": "source", "id": "x".repeat(101)})),
        Err(vec!["id:Max".to_owned()])
    );
}

#[test]
fn connections_failures_use_laravel_rule_names() {
    assert_eq!(
        validate_connections(&json!({"task": "a", "stored": "1"})),
        Ok(())
    );
    assert_eq!(
        validate_connections(&json!({"task": 5})),
        Err(vec!["task:String".to_owned()])
    );
    assert_eq!(
        validate_connections(&json!({"task": "a", "stored": "yes"})),
        Err(vec!["stored:Boolean".to_owned()])
    );
    assert_eq!(
        validate_connections(&json!({})),
        Err(vec!["task:Required".to_owned()])
    );
}

#[test]
fn knowledge_failures_use_laravel_rule_names() {
    assert_eq!(
        validate_knowledge(&json!({"concept": "Queue", "depth": "2"})),
        Ok(())
    );
    assert_eq!(
        validate_knowledge(&json!({"depth": 9, "relations": ["ok", "Bad"]})),
        Err(vec![
            "concept:Required".to_owned(),
            "depth:Between".to_owned(),
            "relations.1:Regex".to_owned()
        ])
    );
    assert_eq!(
        validate_knowledge(&json!({"concept": "q", "depth": 2.5})),
        Err(vec!["depth:Integer".to_owned()])
    );
}

#[test]
fn plan_and_verify_rules_are_kept_for_the_later_port() {
    assert_eq!(
        validate_plan(&json!({"operation": "create"})),
        Err(vec!["description:RequiredIf".to_owned()])
    );
    assert_eq!(
        validate_plan(&json!({"operation": "show", "id": "p"})),
        Ok(())
    );
    assert_eq!(
        validate_verify(&json!({"operation": "check_evidence", "candidate": null})),
        Err(vec!["check_id:RequiredIf".to_owned()])
    );
    assert_eq!(
        validate_verify(&json!({"operation": "run", "attempt": 0})),
        Err(vec!["attempt:Min".to_owned()])
    );
}
