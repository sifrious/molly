//! Deterministic complexity measurements for Molly.
//!
//! Each module ports one PHP class from `src/Complexity` and is tested against a
//! corpus whose expected output the PHP class generated, so both runtimes report
//! the same numbers. Nothing here calls a model or combines measurements into a score.
//!
//! Clever runs through [`Clever`]: `Clever::new(&config).scan()` runs the four probes
//! ([`ProbeKind::ALL`]) and writes the report that `php artisan clever:scan` writes.

mod clever;
mod clever_config;
mod git;
mod git_status;
mod line_classifier;
mod metric_rows;
mod name_only_log;
mod php_text;
mod probe;
mod probes;
mod report;
mod report_value;
mod source_files;
pub mod structure;
mod weld_scanner;

pub use clever::Clever;
pub use clever_config::CleverConfig;
pub use git::{Git, GitContext, MalformedUtf8};
pub use git_status::GitStatus;
pub use line_classifier::{LineCounts, count_lines};
pub use metric_rows::{MAX_LIST_ROWS, MetricRow, build_metric_rows};
pub use name_only_log::{
    ByteFileTouches, ByteLogAggregate, FileTouches, LogAggregate, aggregate_name_only_log,
    aggregate_name_only_log_bytes,
};
pub use probe::{InvalidUtf8, ProbeKind, ProbeResult, ProbeStatus};
pub use report::{
    ReportError, ReportRead, ReportRepository, ReportWriter, SCHEMA_VERSION, encode_document,
    iso8601_utc,
};
pub use source_files::{FoundFiles, SourceFiles};
pub use weld_scanner::{
    BareStatic, DEFAULT_FACADE_ALIASES, StaticKind, WeldScan, WeldScanner, WeldedNew,
};
