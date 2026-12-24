//! Port of `src/Complexity/Clever.php`: run the registered probes and write the report.
//!
//! `Clever::enabled()` in PHP refuses to run in production and otherwise reads
//! `molly-complexity.enabled`. That is a decision of the PHP host. Here the caller decides, and
//! the `molly-core clever` commands take an explicit `--enable` flag.

use crate::clever_config::CleverConfig;
use crate::git::Git;
use crate::probe::{ProbeKind, ProbeResult};
use crate::report::{ReportError, ReportRepository, ReportWriter};

/// One configured run of Clever against one root.
pub struct Clever<'a> {
    config: &'a CleverConfig,
    git: Git,
}

impl<'a> Clever<'a> {
    #[must_use]
    pub fn new(config: &'a CleverConfig) -> Self {
        Clever {
            config,
            git: Git::new(config),
        }
    }

    /// The registered probes, in the order the report lists them before sorting.
    #[must_use]
    pub fn probes(&self) -> [ProbeKind; 4] {
        ProbeKind::ALL
    }

    /// Run every probe and overwrite the report file.
    ///
    /// # Errors
    ///
    /// [`ReportError`] when a measured value or the report cannot be written. A probe that
    /// cannot run is an `error` or `skipped` result, never a clean one.
    pub fn scan(&self) -> Result<Vec<ProbeResult>, ReportError> {
        let mut results = Vec::new();
        for probe in self.probes() {
            results.push(self.run(probe)?);
        }

        self.writer().write_all(&results)?;

        Ok(results)
    }

    /// Run one probe and merge only its section into the report. Returns the result and
    /// whether an unreadable report was replaced.
    ///
    /// # Errors
    ///
    /// [`ReportError`] when a measured value or the report cannot be written.
    pub fn scan_one(&self, kind: ProbeKind) -> Result<(ProbeResult, bool), ReportError> {
        let result = self.run(kind)?;
        let writer = self.writer();
        writer.merge_one(&result)?;

        Ok((result, writer.started_fresh()))
    }

    #[must_use]
    pub fn reports(&self) -> ReportRepository<'a> {
        ReportRepository::new(self.config)
    }

    fn run(&self, kind: ProbeKind) -> Result<ProbeResult, ReportError> {
        kind.run(self.config, &self.git)
            .map_err(|_| ReportError::MalformedUtf8)
    }

    fn writer(&self) -> ReportWriter<'_> {
        ReportWriter::new(self.config, &self.git)
    }
}
