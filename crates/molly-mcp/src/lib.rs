//! Molly's Rust MCP server pieces, ported from `src/Mcp` (MME-9516).
//!
//! The port is in progress: a function whose body is still `todo!()` has not been ported yet,
//! and its PHP-parity test lands with the port.

pub mod connections_input;
pub mod guide_input;
pub mod knowledge_input;
pub mod plan_input;
pub mod tool_descriptors;
pub mod verify_input;

pub mod engineering;
pub mod stdio;
