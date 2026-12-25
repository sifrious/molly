//! Molly's Rust MCP server pieces, ported from `src/Mcp` (MME-9516).
//!
//! Two servers live here. [`server`] is the Molly server behind `molly-core mcp`: the read-only
//! tools of `src/Mcp/MollyServer.php`, with the same names, schemas and output. [`stdio`] and
//! [`engineering`] are the separate three-graph engineering server behind the `molly-mcp` binary.
//! With `--read-tools` that binary also serves the read-only `molly_knowledge`, `molly_plan`
//! (show) and `molly_verify` (latest, check_evidence) of [`readonly`]; their writes are refused.
//!
//! The `molly_knowledge`, `molly_plan` and `molly_verify` argument validators
//! ([`knowledge_input`], [`plan_input`], [`verify_input`]) run on the engine in `validation.rs`,
//! which is checked against a corpus PHP generated. [`server`] validates through [`validator`].

// `SeamFailure` carries the whole `SeamError::toArray()` payload, so every seam function returns a large `Err`.
#![allow(clippy::result_large_err)]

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

pub mod catalog;
pub mod cli;
pub mod connections;
pub mod guide;
pub mod knowledge;
pub mod lesson;
pub mod php_json;
pub mod prompts;
pub mod resources;
pub mod seam;
pub mod seam_coverage;
pub mod seam_error;
pub mod seam_graph;
pub mod seam_graph_project;
pub mod seam_graph_records;
pub mod seam_graph_span;
pub mod seam_graph_steps;
pub mod seam_graph_workspace;
pub mod seam_packs;
pub mod seam_preview;
pub mod seam_run_decision;
pub mod seam_run_guard;
pub mod seam_run_progress;
pub mod seam_run_store;
pub mod seam_run_value;
pub mod seam_runs;
pub mod seam_schema;
pub mod seam_semver;
pub mod server;
pub mod tools;
pub mod validator;
