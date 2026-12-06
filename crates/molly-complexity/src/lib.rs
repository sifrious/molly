//! Deterministic complexity measurements for Molly.
//!
//! Each module ports one PHP class from `src/Complexity` and is tested against a
//! corpus whose expected output the PHP class generated, so both runtimes report
//! the same numbers. Nothing here calls a model or combines measurements into a score.

mod line_classifier;

pub use line_classifier::{LineCounts, count_lines};
