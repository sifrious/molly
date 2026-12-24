//! MCP tool metadata, ported from the `#[Name]`, `#[Description]` and `#[IsReadOnly]`
//! attributes on `src/Mcp/MollyGuide.php`, `MollyConnections.php` and `MollyKnowledge.php`.

use std::sync::OnceLock;

use crate::catalog::catalog;

/// What a tool advertises in `tools/list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolDescriptor {
    pub name: &'static str,
    pub description: &'static str,
    pub read_only: bool,
}

/// The descriptor for a tool, by its short key: `"guide"` (`MollyGuide`), `"connections"`
/// (`MollyConnections`) or `"knowledge"` (`MollyKnowledge`). Any other key gives `None`.
/// Copy the `name` and `description` strings exactly from the PHP attributes; `read_only` is
/// true when the class has `#[IsReadOnly]`.
pub fn descriptor(tool: &str) -> Option<ToolDescriptor> {
    match tool {
        "guide" => Some(ToolDescriptor {
            name: "molly_guide",
            description: "Read the offline planning graph, or a source passage with its citation, pinned revision, and digest. No network request is made.",
            read_only: true,
        }),
        "connections" => Some(ToolDescriptor {
            name: "molly_connections",
            description: "Read Amp threads linked to a task nickname or UUID, including prior exact associations. By default, read current Amp executor status. stored=true reads only saved user links and leaves connection state unknown. No work starts, no target is selected, and an Amp executor is not a verified Orb identity.",
            read_only: true,
        }),
        "knowledge" => Some(ToolDescriptor {
            name: "molly_knowledge",
            description: "Read a small, version-matched neighborhood from Molly's local Laravel, NativePHP, or tarpit knowledge graph. Results contain source provenance for every node and relationship. Index with molly:knowledge:index laravel, nativephp, or tarpit. NativePHP Desktop v2 and Mobile v4 stay separate. Tarpit notes are not a quality score. Project graphs are separate and use molly:project:index.",
            read_only: true,
        }),
        _ => None,
    }
}

/// The `inputSchema` of a tool as Laravel MCP's `Tool::toArray` publishes it in `tools/list`:
/// the tool's `schema()` wrapped as an object schema (`{"properties": {...}, "type": "object",
/// "required": [...]}`), as compact JSON with the keys in the order PHP produces them. The
/// tool key is the same short key as `descriptor` (`"guide"`, `"connections"`, `"knowledge"`).
/// Any other key gives `None`.
///
/// The text comes from `php_catalog.json`, the `tools/list` entries the PHP server printed, so it
/// is the same schema the Rust server lists.
pub fn input_schema(tool: &str) -> Option<&'static str> {
    static SCHEMAS: OnceLock<Vec<(&'static str, String)>> = OnceLock::new();
    let schemas = SCHEMAS.get_or_init(|| {
        [
            ("guide", "molly_guide"),
            ("connections", "molly_connections"),
            ("knowledge", "molly_knowledge"),
        ]
        .into_iter()
        .filter_map(|(key, name)| {
            let entry = catalog().tool(name)?;
            Some((key, serde_json::to_string(&entry["inputSchema"]).ok()?))
        })
        .collect()
    });
    schemas
        .iter()
        .find(|(key, _)| *key == tool)
        .map(|(_, text)| text.as_str())
}
