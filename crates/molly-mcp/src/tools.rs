//! Tool dispatch for the Molly MCP server.

use serde_json::Value;

use crate::server::{MollyConfig, ToolOutcome};
use crate::{connections, guide, knowledge, lesson, seam};

/// Runs the named tool. The caller has already checked that the catalog lists it.
pub fn call(config: &MollyConfig, name: &str, arguments: &Value) -> ToolOutcome {
    match name {
        "molly_guide" => guide::call(config, arguments),
        "molly_knowledge" => knowledge::call(config, arguments),
        "molly_connections" => connections::call(config, arguments),
        "molly_lesson" => lesson::call(config, arguments),
        "molly_seam" => seam::call(config, arguments),
        "molly_seam_read" => seam::call_read(config, arguments),
        other => ToolOutcome::Error(format!(
            "Tool [{other}] is not served by the Rust Molly server."
        )),
    }
}
