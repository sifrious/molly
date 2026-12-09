//! MCP tool metadata, ported from the `#[Name]`, `#[Description]` and `#[IsReadOnly]`
//! attributes on `src/Mcp/MollyGuide.php`, `MollyConnections.php` and `MollyKnowledge.php`.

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
pub fn descriptor(_tool: &str) -> Option<ToolDescriptor> {
    todo!("MME-9516: port the tool attributes")
}
