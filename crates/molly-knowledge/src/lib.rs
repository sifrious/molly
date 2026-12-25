//! Native Rust knowledge-graph store, three-graph namespaces, versioned evidence schema,
//! exact-version framework documentation retrieval, application source indexing, shared
//! citation verification, and evidence compilation across the three graphs and every further
//! graph a workspace registers, with the reusable structures they name
//! (MME-9513 / MME-9363 / MME-9525 / MME-9606).

pub mod app_index;
pub mod citation;
pub mod citation_check;
pub mod compiler;
pub mod composer_lock;
pub mod context_pack;
pub mod evidence;
pub mod framework_docs;
pub mod graph_cache;
pub mod graph_cache_entry;
pub mod graph_manifest;
pub mod graph_query;
pub mod graph_result;
pub mod graph_schema;
pub mod graph_snapshot;
pub mod index_history;
pub mod laravel_version;
pub mod manifest_freshness;
pub mod manifest_units;
pub mod namespaces;
pub mod record_ids;
pub mod registered_graph;
pub mod reuse;
pub mod store;
pub mod work_graph;
