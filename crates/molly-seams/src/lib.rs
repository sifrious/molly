//! Read-only Rust port of Molly's seam catalogue and instruction packs (MOLLY-RUST-06, MME-9512).
//!
//! Each module ports one read path from `src/Seams` and is tested against output the PHP class
//! produces. Execution adapters (`HttpTestAdapter`, `ConsoleTestAdapter`) stay in PHP.
//!
//! | Module | PHP source |
//! | --- | --- |
//! | [`packs`] | `PackFiles`, `InstructionPacks` |
//! | [`schema`] | `ValidateSchema` |
//! | [`coverage`] | `SeamCoverage` |
//! | [`graph_project`], [`graph_records`], [`graph_read`] | `SeamGraph`, `SeamGraphRecords`, `ProjectSeamGraph` without a revision |
//! | [`declaration_span`] | `DeclarationSpan` |
//!
//! [`ask`] is not a port. It is the read-only seam guidance `molly-core ask` and the `molly-mcp`
//! engineering tools add to a compiled evidence pack (MME-9852): applicable packs with their
//! precedence, compatibility and executable status, native Laravel idioms, advisory Tarpit and
//! Clever evidence from the cited spans, and draft-only handoffs.

// A seam error carries the whole PHP `SeamError` (expected, observed, repair), so it is large.
// Every failure is rare and read once, so boxing it would only add noise at each call.
#![allow(clippy::result_large_err)]

pub mod ask;
mod ask_complexity;
mod ask_handoff;
mod ask_idioms;
mod canonical;
pub mod coverage;
pub mod declaration_span;
mod error;
pub mod graph_project;
pub mod graph_read;
pub mod graph_records;
pub mod graph_steps;
pub mod graph_template;
pub mod graph_workspace;
mod pack_path;
pub mod packs;
mod pattern;
mod php_json;
mod rules;
pub mod schema;
mod schema_messages;
pub mod semver;
pub mod value;

pub use canonical::{CanonicalError, canonical_json, canonical_json_from_text};
pub use error::{DEFAULT_REPAIR, SeamError, split_code};
pub use pack_path::{is_allowed_relative_path, resolve_pack_path};
