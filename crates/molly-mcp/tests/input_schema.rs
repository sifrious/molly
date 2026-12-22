//! `input_schema()` against the PHP `Tool::toArray` output, byte for byte, and the contract file.

use molly_mcp::tool_descriptors::{descriptor, input_schema};
use serde_json::Value;

fn php() -> Value {
    serde_json::from_str(include_str!("fixtures/php-tools.json")).expect("php-tools.json")
}

const KEYS: [&str; 5] = ["guide", "connections", "knowledge", "plan", "verify"];

#[test]
fn schemas_match_php_bytes() {
    let php = php();
    for key in KEYS {
        let want = php["tools"][key]["input_schema"].as_str().expect("schema");
        assert_eq!(input_schema(key), Some(want), "{key}");
    }
}

#[test]
fn descriptors_match_php() {
    let php = php();
    for key in KEYS {
        let d = descriptor(key).unwrap_or_else(|| panic!("no descriptor for {key}"));
        assert_eq!(d.name, php["tools"][key]["name"].as_str().unwrap(), "{key}");
        assert_eq!(
            d.description,
            php["tools"][key]["description"].as_str().unwrap(),
            "{key}"
        );
        let read_only = php["tools"][key]["annotations"]["readOnlyHint"] == Value::Bool(true);
        assert_eq!(d.read_only, read_only, "{key}");
    }
}

#[test]
fn unknown_tool_has_no_schema() {
    assert_eq!(input_schema("molly_task"), None);
    assert_eq!(input_schema(""), None);
}

/// Every contract property is advertised by the PHP schema, with the same type, enum, `required`
/// list and numeric bounds. The contract is stricter than PHP in places (`minLength`, patterns,
/// `maxLength`); those limits are enforced by the validators, not advertised, and the contract
/// issue is filed in docs/rust/wave1/contract-issues/r8.md.
#[test]
fn schemas_agree_with_the_contract_where_php_advertises() {
    let contract: Value = serde_json::from_str(include_str!(
        "../../../contracts/wave0/molly-mcp/php-tools-not-ported.json"
    ))
    .unwrap();
    let mut gaps: Vec<String> = Vec::new();
    for tool in contract["tools"].as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        let key = name.trim_start_matches("molly_");
        let published: Value = serde_json::from_str(input_schema(key).unwrap()).unwrap();
        assert_eq!(published["type"], tool["inputSchema"]["type"], "{name}");
        assert_eq!(
            published["required"], tool["inputSchema"]["required"],
            "{name}"
        );
        let want = tool["inputSchema"]["properties"].as_object().unwrap();
        let got = published["properties"].as_object().unwrap();
        assert_eq!(
            want.keys().collect::<std::collections::BTreeSet<_>>(),
            got.keys().collect::<std::collections::BTreeSet<_>>(),
            "{name} property names"
        );
        for (property, schema) in want {
            for field in ["type", "enum", "minimum", "maximum", "maxItems"] {
                if schema[field].is_null() {
                    continue;
                }
                if got[property][field].is_null() {
                    gaps.push(format!("{name}.{property}.{field}"));
                } else {
                    assert_eq!(
                        got[property][field], schema[field],
                        "{name}.{property}.{field}"
                    );
                }
            }
        }
        assert_eq!(
            published["annotations"],
            Value::Null,
            "inputSchema carries no annotations"
        );
        assert_eq!(
            descriptor(key).unwrap().description,
            tool["description"].as_str().unwrap(),
            "{name} description"
        );
    }
    // molly-mcp-tools 1.1: `inputSchema` is exactly what PHP publishes, and the stricter limits
    // the validators enforce moved to `enforced_input_schema`.
    assert!(
        gaps.is_empty(),
        "inputSchema limits PHP does not advertise: {gaps:?}"
    );
    let enforced = |name: &str| {
        contract["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap()["enforced_input_schema"]["properties"]
            .clone()
    };
    assert!(enforced("molly_knowledge")["namespace"]["enum"].is_array());
    assert_eq!(enforced("molly_verify")["attempt"]["minimum"], 1);
}
