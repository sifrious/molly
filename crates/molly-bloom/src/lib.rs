//! Bloom contract plumbing for Molly, ported from `src/Contracts` (MME-9515).
//!
//! The port is in progress: a function whose body is still `todo!()` has not been ported yet,
//! and its PHP-parity test lands with the port. Errors are the PHP exception messages.

pub mod display_status;
pub mod json_codec;
pub mod json_ids;
pub mod json_lists;
pub mod json_scalars;
