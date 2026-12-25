//! Port of `Probes/Probe.php`, `BaseProbe.php`, `ProbeResult.php` and `ProbeStatus.php`.
//!
//! The four probes are a closed list in the order `config/molly-complexity.php` registers them,
//! so [`ProbeKind`] is an enum rather than an interface. [`ProbeKind::run`] is `BaseProbe::run`:
//! it times the probe and turns a failure into an `error` result, never a clean one.

use std::time::Instant;

use molly_phpjson::Value;

use crate::clever_config::CleverConfig;
use crate::git::{Git, MalformedUtf8};
use crate::probes::{hotspots, lonely_files, owned_diff, welded_call_sites};
use crate::report_value::{Object, optional_text, text, texts};
use crate::source_files::SourceFiles;

/// Whether a probe measured, could not run, or failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeStatus {
    Ok,
    Skipped,
    Error,
}

impl ProbeStatus {
    /// The report value.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ProbeStatus::Ok => "ok",
            ProbeStatus::Skipped => "skipped",
            ProbeStatus::Error => "error",
        }
    }
}

/// One probe's result, PHP's `ProbeResult`. `metrics` is an ordered PHP array.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeResult {
    pub key: &'static str,
    pub name: &'static str,
    pub prints: &'static str,
    pub status: ProbeStatus,
    pub skip_reason: Option<String>,
    pub metrics: Option<Value>,
    pub headline: Option<String>,
    pub hand_verify: String,
    pub pairs_with: &'static str,
    pub caveats: &'static [&'static str],
    pub notes: Vec<String>,
    pub warnings: Vec<String>,
    pub duration_ms: i64,
}

impl ProbeResult {
    /// `ProbeResult::toArray()`: the keys in the order the report prints them.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let strings = |items: &[&str]| {
            texts(
                &items
                    .iter()
                    .map(|item| (*item).to_owned())
                    .collect::<Vec<_>>(),
            )
        };

        Object::new()
            .with("key", text(self.key))
            .with("name", text(self.name))
            .with("prints", text(self.prints))
            .with("status", text(self.status.as_str()))
            .with("skip_reason", optional_text(self.skip_reason.as_deref()))
            .with("metrics", self.metrics.clone().unwrap_or(Value::Null))
            .with("headline", optional_text(self.headline.as_deref()))
            .with("hand_verify", text(&self.hand_verify))
            .with("pairs_with", text(self.pairs_with))
            .with("caveats", strings(self.caveats))
            .with("notes", texts(&self.notes))
            .with("warnings", texts(&self.warnings))
            .with("duration_ms", Value::Int(self.duration_ms))
            .build()
    }
}

/// What a probe's `execute()` produced when it did not fail.
pub(crate) enum Executed {
    Ok {
        metrics: Value,
        headline: String,
        notes: Vec<String>,
        warnings: Vec<String>,
    },
    Skipped(String),
}

/// A probe that stopped. `Error` is a caught exception, which becomes an `error` result.
/// `InvalidUtf8` is a value PHP's `json_encode` rejects while writing the report.
pub(crate) enum ProbeFailure {
    Error(String),
    InvalidUtf8,
}

impl From<MalformedUtf8> for ProbeFailure {
    fn from(_: MalformedUtf8) -> Self {
        ProbeFailure::InvalidUtf8
    }
}

/// Everything a probe reads.
pub(crate) struct ProbeContext<'a> {
    pub config: &'a CleverConfig,
    pub git: &'a Git,
    pub files: SourceFiles<'a>,
}

/// A probe's text as UTF-8, or the failure PHP hits when it encodes the report.
pub(crate) fn utf8(bytes: &[u8]) -> Result<String, ProbeFailure> {
    String::from_utf8(bytes.to_vec()).map_err(|_| ProbeFailure::InvalidUtf8)
}

/// The report cannot be written because a measured value is not valid UTF-8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidUtf8;

/// The four probes, in the order `config('molly-complexity.probes')` runs them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeKind {
    OwnedDiff,
    WeldedCallSites,
    LonelyFiles,
    Hotspots,
}

impl ProbeKind {
    /// Registration order.
    pub const ALL: [ProbeKind; 4] = [
        ProbeKind::OwnedDiff,
        ProbeKind::WeldedCallSites,
        ProbeKind::LonelyFiles,
        ProbeKind::Hotspots,
    ];

    /// The stable report section key, `c1` to `c4`.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            ProbeKind::OwnedDiff => "c1",
            ProbeKind::WeldedCallSites => "c2",
            ProbeKind::LonelyFiles => "c3",
            ProbeKind::Hotspots => "c4",
        }
    }

    /// The verbatim talk name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            ProbeKind::OwnedDiff => "The owned diff",
            ProbeKind::WeldedCallSites => "The welded call sites",
            ProbeKind::LonelyFiles => "The lonely files",
            ProbeKind::Hotspots => "The hotspots",
        }
    }

    /// What the probe prints, in the report's words.
    #[must_use]
    pub fn prints(self) -> &'static str {
        match self {
            ProbeKind::OwnedDiff => owned_diff::PRINTS,
            ProbeKind::WeldedCallSites => welded_call_sites::PRINTS,
            ProbeKind::LonelyFiles => lonely_files::PRINTS,
            ProbeKind::Hotspots => hotspots::PRINTS,
        }
    }

    fn pairs_with(self) -> &'static str {
        match self {
            ProbeKind::OwnedDiff => owned_diff::PAIRS_WITH,
            ProbeKind::WeldedCallSites => welded_call_sites::PAIRS_WITH,
            ProbeKind::LonelyFiles => lonely_files::PAIRS_WITH,
            ProbeKind::Hotspots => hotspots::PAIRS_WITH,
        }
    }

    /// The limitations the report prints beside the probe's numbers.
    #[must_use]
    pub fn caveats(self) -> &'static [&'static str] {
        match self {
            ProbeKind::OwnedDiff => &owned_diff::CAVEATS,
            ProbeKind::WeldedCallSites => &welded_call_sites::CAVEATS,
            ProbeKind::LonelyFiles => &lonely_files::CAVEATS,
            ProbeKind::Hotspots => &hotspots::CAVEATS,
        }
    }

    /// The shell one-liner that recomputes this probe's numbers by hand.
    #[must_use]
    pub fn hand_verify(self, config: &CleverConfig) -> String {
        match self {
            ProbeKind::OwnedDiff => owned_diff::hand_verify(config),
            ProbeKind::WeldedCallSites => welded_call_sites::hand_verify(config),
            ProbeKind::LonelyFiles => lonely_files::HAND_VERIFY.to_owned(),
            ProbeKind::Hotspots => hotspots::hand_verify(config),
        }
    }

    /// Parse a probe's report key or command word.
    #[must_use]
    pub fn from_command(word: &str) -> Option<ProbeKind> {
        match word {
            "owned-diff" => Some(ProbeKind::OwnedDiff),
            "welds" => Some(ProbeKind::WeldedCallSites),
            "lonely-files" | "lonely" => Some(ProbeKind::LonelyFiles),
            "hotspots" => Some(ProbeKind::Hotspots),
            _ => None,
        }
    }

    /// `BaseProbe::run()`.
    ///
    /// # Errors
    ///
    /// [`InvalidUtf8`] when a measured path or name is not valid UTF-8, which PHP only notices
    /// when it writes the report.
    pub fn run(self, config: &CleverConfig, git: &Git) -> Result<ProbeResult, InvalidUtf8> {
        let start = Instant::now();
        let context = ProbeContext {
            config,
            git,
            files: SourceFiles::new(config),
        };

        let executed = match self {
            ProbeKind::OwnedDiff => owned_diff::execute(&context),
            ProbeKind::WeldedCallSites => welded_call_sites::execute(&context),
            ProbeKind::LonelyFiles => lonely_files::execute(&context),
            ProbeKind::Hotspots => hotspots::execute(&context),
        };

        let parts = match executed {
            Ok(Executed::Ok {
                metrics,
                headline,
                notes,
                warnings,
            }) => Parts {
                status: ProbeStatus::Ok,
                metrics: Some(metrics),
                headline: Some(headline),
                notes,
                warnings,
                ..Parts::default()
            },
            Ok(Executed::Skipped(reason)) => Parts {
                status: ProbeStatus::Skipped,
                skip_reason: Some(reason),
                ..Parts::default()
            },
            Err(ProbeFailure::Error(message)) => Parts {
                status: ProbeStatus::Error,
                skip_reason: Some(message),
                ..Parts::default()
            },
            Err(ProbeFailure::InvalidUtf8) => return Err(InvalidUtf8),
        };

        Ok(ProbeResult {
            key: self.key(),
            name: self.name(),
            prints: self.prints(),
            status: parts.status,
            skip_reason: parts.skip_reason,
            metrics: parts.metrics,
            headline: parts.headline,
            hand_verify: self.hand_verify(config),
            pairs_with: self.pairs_with(),
            caveats: self.caveats(),
            notes: parts.notes,
            warnings: parts.warnings,
            duration_ms: i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX),
        })
    }
}

/// The parts of a result that depend on how the probe ended.
struct Parts {
    status: ProbeStatus,
    skip_reason: Option<String>,
    metrics: Option<Value>,
    headline: Option<String>,
    notes: Vec<String>,
    warnings: Vec<String>,
}

impl Default for Parts {
    fn default() -> Self {
        Parts {
            status: ProbeStatus::Error,
            skip_reason: None,
            metrics: None,
            headline: None,
            notes: Vec::new(),
            warnings: Vec::new(),
        }
    }
}
