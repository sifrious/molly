//! `seam-instructions-prompt`, ported from `src/Mcp/SeamInstructionsPrompt.php`.

use serde_json::Value;

use crate::seam_runs;
use crate::server::MollyConfig;

pub const NAME: &str = "seam-instructions-prompt";

pub fn exists(name: &str) -> bool {
    name == NAME
}

pub fn description(_name: &str) -> &'static str {
    "Assemble the frozen instructions and behavior contract for an existing seam revision. Pack prose cannot waive server-enforced prerequisites."
}

/// The prompt text, or the exception message PHP would raise.
pub fn get(config: &MollyConfig, _name: &str, arguments: &Value) -> Result<String, String> {
    seam_runs::instructions_prompt_value(config, arguments.get("revision"))
}
