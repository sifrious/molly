//! Port of `Report/ReportRepository.php` and `Report/ReportWriter.php`.
//!
//! The report is one flat pretty-printed JSON document, overwritten atomically (temp file, then
//! rename) every run. The bytes match PHP's
//! `json_encode(..., JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)` plus a
//! trailing newline. Two fields change on every run: `generated_at` and each probe's
//! `duration_ms`. Parity checks normalize those two and nothing else.

use std::cell::Cell;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use molly_phpjson::{Array, Key, Options, Value, decode, encode};

use crate::clever_config::CleverConfig;
use crate::git::Git;
use crate::php_text;
use crate::probe::ProbeResult;
use crate::report_value::{Object, text};

/// `ReportRepository::SCHEMA_VERSION`.
pub const SCHEMA_VERSION: i64 = 1;

/// Why a report could not be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportError {
    /// A measured value is not valid UTF-8, so `json_encode` throws.
    MalformedUtf8,
    /// The report directory or file could not be written; the message names the path.
    Write(String),
}

impl std::fmt::Display for ReportError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReportError::MalformedUtf8 => {
                formatter.write_str("Malformed UTF-8 characters, possibly incorrectly encoded")
            }
            ReportError::Write(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for ReportError {}

/// What `ReportRepository::read()` found.
#[derive(Debug, Clone, PartialEq)]
pub enum ReportRead {
    /// No report file.
    Missing,
    /// A file that is not valid JSON or has another `schema_version`.
    Corrupt,
    /// The decoded document.
    Document(Array),
}

/// The read side of the report file. A missing file is not corrupt.
pub struct ReportRepository<'a> {
    config: &'a CleverConfig,
}

impl<'a> ReportRepository<'a> {
    #[must_use]
    pub fn new(config: &'a CleverConfig) -> Self {
        ReportRepository { config }
    }

    #[must_use]
    pub fn path(&self) -> &str {
        &self.config.report_path
    }

    #[must_use]
    pub fn read(&self) -> ReportRead {
        let path = Path::new(self.path());
        if !path.is_file() {
            return ReportRead::Missing;
        }

        let Ok(bytes) = std::fs::read(path) else {
            return ReportRead::Corrupt;
        };
        let Ok(contents) = String::from_utf8(bytes) else {
            return ReportRead::Corrupt;
        };
        let Ok(Value::Array(document)) = decode(&contents, 512) else {
            return ReportRead::Corrupt;
        };

        match document.get(&Key::Str("schema_version".to_owned())) {
            Some(Value::Int(version)) if *version == SCHEMA_VERSION => {
                ReportRead::Document(document)
            }
            _ => ReportRead::Corrupt,
        }
    }
}

/// The write side of the report.
pub struct ReportWriter<'a> {
    repository: ReportRepository<'a>,
    config: &'a CleverConfig,
    git: &'a Git,
    started_fresh: Cell<bool>,
}

impl<'a> ReportWriter<'a> {
    #[must_use]
    pub fn new(config: &'a CleverConfig, git: &'a Git) -> Self {
        ReportWriter {
            repository: ReportRepository::new(config),
            config,
            git,
            started_fresh: Cell::new(false),
        }
    }

    /// Full overwrite (`clever:scan`): probe keys from earlier runs are dropped. Returns the
    /// document written.
    ///
    /// # Errors
    ///
    /// [`ReportError`] when the document cannot be encoded or written.
    pub fn write_all(&self, results: &[ProbeResult]) -> Result<Value, ReportError> {
        let probes = results
            .iter()
            .map(|result| (result.key.to_owned(), result.to_value()))
            .collect();

        self.write(probes)
    }

    /// Read-modify-write (single-probe commands): replaces only this probe's section. A missing
    /// report starts fresh silently. A corrupt one starts fresh with [`Self::started_fresh`] set.
    ///
    /// # Errors
    ///
    /// [`ReportError`] when the document cannot be encoded or written.
    pub fn merge_one(&self, result: &ProbeResult) -> Result<Value, ReportError> {
        let existing = self.repository.read();
        self.started_fresh.set(existing == ReportRead::Corrupt);

        let mut probes: Vec<(String, Value)> = Vec::new();

        if let ReportRead::Document(document) = &existing
            && let Some(Value::Array(sections)) = document.get(&Key::Str("probes".to_owned()))
        {
            for (key, entry) in sections.iter() {
                if let (Key::Str(name), Value::Array(_)) = (key, entry) {
                    probes.push((name.clone(), entry.clone()));
                }
            }
        }

        let section = result.to_value();
        match probes.iter_mut().find(|(name, _)| name == result.key) {
            Some((_, entry)) => *entry = section,
            None => probes.push((result.key.to_owned(), section)),
        }

        self.write(probes)
    }

    /// True when the last [`Self::merge_one`] found a report it could not use.
    #[must_use]
    pub fn started_fresh(&self) -> bool {
        self.started_fresh.get()
    }

    fn write(&self, mut probes: Vec<(String, Value)>) -> Result<Value, ReportError> {
        // `uksort($probes, strnatcmp(...))`: natural order, stable.
        probes.sort_by(|(left, _), (right, _)| {
            php_text::strnatcmp(left.as_bytes(), right.as_bytes())
        });

        let mut sections = Array::new();
        for (name, entry) in probes {
            sections.set(molly_phpjson::key_from_str(&name), entry);
        }

        let git = self.git.context().map_err(|_| ReportError::MalformedUtf8)?;

        let document = Object::new()
            .with("schema_version", Value::Int(SCHEMA_VERSION))
            .with("generated_at", text(&iso8601_now()))
            .with("app_name", text(&self.config.app_name))
            .with("environment", text(&self.config.environment))
            .with("git", git.to_value())
            .with("package_version", text(&self.config.package_version))
            .with("probes", Value::Array(sections))
            .build();

        atomic_write(self.repository.path(), &document)?;

        Ok(document)
    }
}

/// The document as the file holds it: pretty printed, slashes and Unicode unescaped, one
/// trailing newline.
///
/// # Errors
///
/// [`ReportError::MalformedUtf8`] when the value cannot be encoded.
pub fn encode_document(document: &Value) -> Result<String, ReportError> {
    let options = Options {
        pretty_print: true,
        ..Options::default()
    };

    encode(document, options)
        .map(|json| format!("{json}\n"))
        .map_err(|_| ReportError::MalformedUtf8)
}

/// Overwrite the file through a temporary file beside it, then rename.
fn atomic_write(path: &str, document: &Value) -> Result<(), ReportError> {
    let json = encode_document(document)?;

    if let Some(directory) = Path::new(path).parent()
        && !directory.as_os_str().is_empty()
        && !directory.is_dir()
        && let Err(error) = std::fs::create_dir_all(directory)
        && !directory.is_dir()
    {
        return Err(ReportError::Write(format!(
            "DIRECTORY_UNWRITABLE: Molly could not create {} ({}). Check free disk space and that the parent directory is writable.",
            directory.display(),
            reason(&error)
        )));
    }

    let temporary = format!("{path}.tmp");
    std::fs::write(&temporary, json.as_bytes()).map_err(|_| {
        ReportError::Write(format!(
            "Could not write the report temp file [{temporary}]."
        ))
    })?;

    if std::fs::rename(&temporary, path).is_err() {
        let _ = std::fs::remove_file(&temporary);

        return Err(ReportError::Write(format!(
            "Could not move the report into place at [{path}]."
        )));
    }

    Ok(())
}

fn reason(error: &std::io::Error) -> String {
    let message = error.to_string();
    match message.split_once(" (os error") {
        Some((reason, _)) => reason.to_owned(),
        None => message,
    }
}

/// `Date::now()->toIso8601String()` in UTC: `2026-12-23T12:34:56+00:00`.
fn iso8601_now() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(0));

    iso8601_utc(seconds)
}

/// Seconds since the Unix epoch as an ISO 8601 UTC time with a `+00:00` offset.
#[must_use]
pub fn iso8601_utc(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);

    // Howard Hinnant's civil-from-days algorithm.
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);

    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}+00:00",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso8601_utc_prints_the_php_format() {
        assert_eq!(iso8601_utc(0), "1970-01-01T00:00:00+00:00");
        assert_eq!(iso8601_utc(951_782_400), "2000-02-29T00:00:00+00:00");
        assert_eq!(iso8601_utc(1_798_031_696), "2026-12-23T13:14:56+00:00");
    }
}
