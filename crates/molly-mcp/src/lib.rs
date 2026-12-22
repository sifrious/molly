//! Molly's Rust MCP server pieces, ported from `src/Mcp` (MME-9516).
//!
//! Ported: `tool_descriptors` (names, descriptions and the `inputSchema` bytes Laravel MCP
//! publishes), the `molly_knowledge`, `molly_plan` and `molly_verify` argument validators, and
//! the read-only versions of those three tools (`readonly`). Not ported: `guide_input` and
//! `connections_input` still hold `todo!()` bodies, and no Rust tool serves `molly_guide`,
//! `molly_connections`, `molly_task`, `molly_seam`, `molly_seam_read` or `molly_lesson`.

pub mod connections_input;
pub mod guide_input;
pub mod knowledge_input;
pub mod plan_input;
pub mod tool_descriptors;
pub mod verify_input;

pub mod engineering;
pub mod readonly;
pub mod stdio;
mod validation;
