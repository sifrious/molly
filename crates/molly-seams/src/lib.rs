//! Read-only Rust port of Molly's seam catalogue and instruction packs (MOLLY-RUST-06, MME-9512).
//!
//! Each module ports one read path from `src/Seams` and is tested against output the PHP class
//! produced on main. Execution adapters (`HttpTestAdapter`, `ConsoleTestAdapter`) stay in PHP.

mod canonical;
mod error;
mod pack_path;

pub use canonical::{CanonicalError, canonical_json, canonical_json_from_text};
pub use error::SeamError;
pub use pack_path::{is_allowed_relative_path, resolve_pack_path};
