//! Knowledge-graph records for Molly, ported from `src/Knowledge` (MME-9513).
//!
//! Each module mirrors one PHP class. The port is in progress: a function whose body is
//! still `todo!()` has not been ported yet, and its PHP-parity test lands with the port.

pub mod citation;
pub mod composer_lock;
pub mod context_pack;
pub mod graph_cache;
pub mod graph_cache_entry;
pub mod graph_manifest;
pub mod graph_query;
pub mod graph_result;
pub mod graph_schema;
pub mod graph_snapshot;
pub mod laravel_version;
pub mod manifest_freshness;
pub mod manifest_units;
pub mod record_ids;
