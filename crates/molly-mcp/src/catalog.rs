//! The tool, resource-template and prompt listings, captured from `MollyServer`.
//!
//! `php_catalog.json` holds the entries the PHP server printed for `tools/list`,
//! `resources/templates/list` and `prompts/list`, restricted to what the Rust server implements.
//! `molly_plan`, `molly_task` and `molly_verify` are absent on purpose: they start or change runs
//! and stay on the PHP server until MOLLY-RUST-11.

use std::sync::OnceLock;

use serde_json::Value;

const CATALOG: &str = include_str!("php_catalog.json");

pub struct Catalog(Value);

/// The parsed catalog.
pub fn catalog() -> &'static Catalog {
    static PARSED: OnceLock<Catalog> = OnceLock::new();
    PARSED.get_or_init(|| {
        Catalog(serde_json::from_str(CATALOG).expect("php_catalog.json is valid JSON"))
    })
}

impl Catalog {
    fn entries(&self, key: &str) -> Vec<Value> {
        self.0
            .get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    }

    pub fn tool_entries(&self) -> Vec<Value> {
        self.entries("tools")
    }

    pub fn template_entries(&self) -> Vec<Value> {
        self.entries("resourceTemplates")
    }

    pub fn prompt_entries(&self) -> Vec<Value> {
        self.entries("prompts")
    }

    pub fn has_tool(&self, name: &str) -> bool {
        self.tool(name).is_some()
    }

    pub fn tool(&self, name: &str) -> Option<Value> {
        self.entries("tools")
            .into_iter()
            .find(|tool| tool.get("name").and_then(Value::as_str) == Some(name))
    }

    pub fn instructions(&self) -> &str {
        self.0
            .get("instructions")
            .and_then(Value::as_str)
            .unwrap_or_default()
    }
}
