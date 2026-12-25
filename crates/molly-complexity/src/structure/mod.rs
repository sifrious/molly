//! Tarpit check F measured in code, a port of PHP's `src/Complexity/Structure` from PR #158
//! (head `8529cc17`) as PR #159 (head `1dffd255`) uses it: file length, function length,
//! executable nesting and duplicate blocks for the files one task may change, before and after
//! the change. Definitions: `docs/reference/structure-evidence.md` on PR #158.
//!
//! Nothing here calls a model, starts a process or reads the filesystem. A threshold crossing
//! is a candidate for review, never a finding, and nothing is combined into a score.

mod duplicates;
mod evidence;
mod json;
pub mod lexer;
mod nesting;
mod observations;
mod php;
mod scopes;
mod stream;

pub use evidence::{
    ANALYZER_VERSION, KEY, MAX_FILES, MAX_PHP_BYTES, MAX_TEXT_BYTES, PHP_GRAMMAR, ProbeResult,
    ProbeStatus, RULES, Rule, SCHEMA_VERSION, Snapshot, compare, paths, scope_digest,
};
pub use json::{escape_slashes, php_encode, php_encode_default, to_php};
pub use php::{CodeLine, FunctionMeasure, Measure, Measured, measure, physical_lines};
