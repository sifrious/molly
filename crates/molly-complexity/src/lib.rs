//! Deterministic complexity measurements for Molly.
//!
//! Each module ports one PHP class from `src/Complexity` and is tested against a
//! corpus whose expected output the PHP class generated, so both runtimes report
//! the same numbers. Nothing here calls a model or combines measurements into a score.

mod git_status;
mod line_classifier;
mod name_only_log;
pub mod structure;

pub use git_status::GitStatus;
pub use line_classifier::{LineCounts, count_lines};
pub use name_only_log::{FileTouches, LogAggregate, aggregate_name_only_log};
