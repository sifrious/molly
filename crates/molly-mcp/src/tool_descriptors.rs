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
        "plan" => Some(ToolDescriptor {
            name: "molly_plan",
            description: "Create, read, answer, or request a TypeSafe suggestion for a saved plan. A suggestion records advice and does not answer a question. Guided plans ask five ordered questions before tasks can be created. guided=false explicitly skips that review. Responses include the next question and cited offline passages. No task runs.",
            read_only: false,
        }),
        "verify" => Some(ToolDescriptor {
            name: "molly_verify",
            description: "Inspect Screen Recording and Accessibility, run the M04 Bloom verification, run it without those permissions, retry checks blocked only by a verifier permission, or read saved evidence. A missing permission is BLOCKED_VERIFIER_PERMISSION. It is not a Molly product failure. This tool does not grant macOS permissions.",
            read_only: false,
        }),
        _ => None,
    }
}

/// The `inputSchema` of a tool as Laravel MCP's `Tool::toArray` publishes it in `tools/list`:
/// the tool's `schema()` wrapped as an object schema (`{"properties": {...}, "type": "object",
/// "required": [...]}`), as compact JSON with the keys in the order PHP produces them. The
/// tool key is the same short key as `descriptor` (`"guide"`, `"connections"`, `"knowledge"`,
/// `"plan"`, `"verify"`). Any other key gives `None`.
///
/// The strings are the output of `Tool::toArray` on the PHP classes, kept in
/// `tests/fixtures/php-tools.json` (regenerate with `tests/fixtures/generate_php.php`); the test
/// `tests/input_schema.rs` compares them byte for byte.
pub fn input_schema(tool: &str) -> Option<&'static str> {
    match tool {
        "guide" => Some(
            r#"{"properties":{"operation":{"enum":["graph","source"],"type":"string"},"id":{"description":"Source ID from the graph; required for source.","type":"string"}},"type":"object","required":["operation"]}"#,
        ),
        "connections" => Some(
            r#"{"properties":{"task":{"description":"Saved task nickname or UUID.","type":"string"},"stored":{"description":"Skip the Amp status probe and read saved associations only. Defaults to false.","type":"boolean"}},"type":"object","required":["task"]}"#,
        ),
        "knowledge" => Some(
            r#"{"properties":{"concept":{"description":"Concept or symbol, such as Queue, Desktop, Mobile, or Tarpit.","type":"string"},"namespace":{"description":"laravel, nativephp, or tarpit. Defaults to laravel.","type":"string"},"version":{"description":"Laravel major version, NativePHP desktop-2 or mobile-4, or tarpit notes-YYYY-MM-DD. Molly detects Laravel and tarpit versions when omitted.","type":"string"},"depth":{"description":"Relationship depth. Defaults to 2.","minimum":0,"maximum":3,"type":"integer"},"limit":{"description":"Maximum nodes. Defaults to 20.","minimum":1,"maximum":40,"type":"integer"},"relations":{"description":"Optional relationship names to include.","maxItems":20,"items":{"type":"string"},"type":"array"}},"type":"object","required":["concept"]}"#,
        ),
        "plan" => Some(
            r#"{"properties":{"operation":{"enum":["create","show","answer","suggest"],"type":"string"},"description":{"description":"Project or feature, required for create; at most 1500 UTF-8 bytes.","type":"string"},"guided":{"description":"Defaults to true. Set false only to explicitly skip guided review.","type":"boolean"},"id":{"description":"Saved plan ID; required for show, answer, and suggest.","type":"string"},"step":{"description":"Current question ID; required for answer.","enum":["outcome","state","laravel","boundaries","verification"],"type":"string"},"answer":{"description":"User decision; required for answer; at most 600 UTF-8 bytes.","type":"string"}},"type":"object","required":["operation"]}"#,
        ),
        "verify" => Some(
            r#"{"properties":{"operation":{"enum":["inspect_permissions","run","run_permissionless","retry_native_ui","latest","check_evidence"],"type":"string"},"evidence":{"description":"Evidence directory. Defaults to storage/molly/acceptance.","type":"string"},"candidate":{"description":"40-character candidate SHA. Must match the installed package commit.","type":"string"},"project":{"description":"Project directory for programmatic Bloom checks.","type":"string"},"task":{"description":"Task id or nickname. Required when the project has more than one task.","type":"string"},"run":{"description":"Run id. Required when the selected task has more than one run.","type":"string"},"check_id":{"description":"Check id, required for check_evidence. Example: M04.2.","type":"string"},"attempt":{"description":"Attempt number for check_evidence. Defaults to the latest attempt.","type":"integer"}},"type":"object","required":["operation"]}"#,
        ),
        _ => None,
    }
}
