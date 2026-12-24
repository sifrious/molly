//! `molly-core clever scan` and the single-probe commands, ports of the PHP commands
//! `clever:scan`, `clever:owned-diff`, `clever:welds`, `clever:lonely-files` and `clever:hotspots`.
//!
//! The commands share one set of flags and write the same report file PHP writes. Whether Clever
//! may run at all is a decision of the PHP host (`Clever::enabled()` refuses production), so here
//! the caller says so with `--enable`; without it a command prints "Clever measurements are
//! disabled." and exits 1, like the PHP commands do.
//!
//! Exit codes: 0 when no probe failed (a skipped probe is not a failure), 1 when a probe has the
//! `error` status, Clever is not enabled, or the report cannot be written, and 2 for usage errors.

use molly_complexity::{
    Clever, CleverConfig, ProbeKind, ProbeResult, ProbeStatus, ReportRead, build_metric_rows,
};
use molly_phpjson::{Options, Value, encode};

/// A command failure: `Usage` exits 2, `Failed` exits 1.
#[derive(Debug)]
pub enum CliError {
    Usage(String),
    Failed(String),
}

/// The flags every Clever command takes.
#[derive(Debug)]
struct Flags {
    enable: bool,
    json: bool,
    config: CleverConfig,
}

fn positive(flag: &str, value: &str) -> Result<usize, CliError> {
    value
        .parse::<usize>()
        .ok()
        .filter(|number| *number > 0)
        .ok_or_else(|| CliError::Usage(format!("{flag} needs a positive whole number.")))
}

fn parse(args: &[&str]) -> Result<Flags, CliError> {
    let mut enable = false;
    let mut json = false;
    let mut root: Option<String> = None;
    let mut report: Option<String> = None;
    let mut single: Vec<(&str, String)> = Vec::new();
    let mut lists: Vec<(&str, Vec<String>)> = Vec::new();

    let mut index = 0;
    while let Some(arg) = args.get(index) {
        index += 1;
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (*arg, None),
        };

        match name {
            "--enable" | "--json" => {
                if inline.is_some() {
                    return Err(CliError::Usage(format!("{name} takes no value.")));
                }
                if name == "--enable" {
                    enable = true;
                } else {
                    json = true;
                }
            }
            "--root" | "--report" | "--app-name" | "--environment" | "--package-version"
            | "--churn-since" | "--churn-limit" | "--lonely-min-lines" | "--lonely-limit"
            | "--max-sites" | "--owned-path" | "--owned-extension" | "--weld-path" | "--facade"
            | "--exclude" => {
                let value = match inline {
                    Some(value) => value,
                    None => {
                        let value = args
                            .get(index)
                            .ok_or_else(|| CliError::Usage(format!("{name} needs a value.")))?;
                        index += 1;
                        (*value).to_owned()
                    }
                };

                match name {
                    "--root" => root = Some(value),
                    "--report" => report = Some(value),
                    "--owned-path" | "--owned-extension" | "--weld-path" | "--facade"
                    | "--exclude" => match lists.iter_mut().find(|(known, _)| *known == name) {
                        Some((_, values)) => values.push(value),
                        None => lists.push((name, vec![value])),
                    },
                    _ => {
                        if single.iter().any(|(known, _)| *known == name) {
                            return Err(CliError::Usage(format!("{name} was given twice.")));
                        }
                        single.push((name, value));
                    }
                }
            }
            _ => {
                return Err(CliError::Usage(format!(
                    "Unexpected argument {}.",
                    arg.split('=').next().unwrap_or(arg)
                )));
            }
        }
    }

    let root = match root {
        Some(root) => root,
        None => std::env::current_dir()
            .map_err(|error| {
                CliError::Failed(format!("Cannot read the current directory: {error}"))
            })?
            .to_string_lossy()
            .into_owned(),
    };
    let mut config = CleverConfig::new(&root);
    if let Some(report) = report {
        config.report_path = report;
    }

    for (name, value) in single {
        match name {
            "--app-name" => config.app_name = value,
            "--environment" => config.environment = value,
            "--package-version" => config.package_version = value,
            "--churn-since" => config.churn_since = Some(value).filter(|since| !since.is_empty()),
            "--churn-limit" => config.churn_limit = positive(name, &value)?,
            "--lonely-min-lines" => {
                config.lonely_min_lines =
                    u64::try_from(positive(name, &value)?).unwrap_or(u64::MAX);
            }
            "--lonely-limit" => config.lonely_limit = positive(name, &value)?,
            "--max-sites" => config.max_sites = positive(name, &value)?,
            _ => {}
        }
    }

    for (name, values) in lists {
        // A list flag replaces the default list. Each value is one item, so an empty value is
        // the empty string, which `--owned-extension` uses to count files without an extension.
        match name {
            "--owned-path" => config.owned_paths = values,
            "--owned-extension" => config.owned_extensions = values,
            "--weld-path" => config.weld_paths = values,
            "--facade" => config.extra_facades = values,
            _ => config.exclude_dirs = values,
        }
    }

    Ok(Flags {
        enable,
        json,
        config,
    })
}

/// `molly-core clever scan`.
pub fn scan(args: &[&str]) -> Result<(String, u8), CliError> {
    let flags = parse(args)?;
    require_enabled(&flags)?;

    let clever = Clever::new(&flags.config);
    let results = clever
        .scan()
        .map_err(|error| CliError::Failed(error.to_string()))?;
    let code = exit_code(&results);

    if flags.json {
        let document = match clever.reports().read() {
            ReportRead::Document(document) => Value::Array(document),
            ReportRead::Missing | ReportRead::Corrupt => Value::Null,
        };

        return Ok((print_json(&document)?, code));
    }

    let mut lines: Vec<String> = results.iter().map(render).collect();
    lines.push(format!("Report written to {}", clever.reports().path()));

    Ok((lines.join("\n"), code))
}

/// `molly-core clever owned-diff|welds|lonely-files|hotspots`.
pub fn probe(kind: ProbeKind, args: &[&str]) -> Result<(String, u8), CliError> {
    let flags = parse(args)?;
    require_enabled(&flags)?;

    let clever = Clever::new(&flags.config);
    let (result, started_fresh) = clever
        .scan_one(kind)
        .map_err(|error| CliError::Failed(error.to_string()))?;
    let code = exit_code(std::slice::from_ref(&result));

    if flags.json {
        return Ok((print_json(&result.to_value())?, code));
    }

    let mut lines = Vec::new();
    if started_fresh {
        lines.push("The existing report could not be read. Writing a new report.".to_owned());
    }
    lines.push(render(&result));
    lines.push(format!("Report updated at {}", clever.reports().path()));

    Ok((lines.join("\n"), code))
}

fn require_enabled(flags: &Flags) -> Result<(), CliError> {
    if flags.enable {
        Ok(())
    } else {
        Err(CliError::Failed(
            "Clever measurements are disabled. Pass --enable to measure.".to_owned(),
        ))
    }
}

/// A probe error fails the command; a skip does not.
fn exit_code(results: &[ProbeResult]) -> u8 {
    u8::from(
        results
            .iter()
            .any(|result| result.status == ProbeStatus::Error),
    )
}

/// Pretty JSON as `writeJson()` prints it, without the final newline `main` adds.
fn print_json(value: &Value) -> Result<String, CliError> {
    let options = Options {
        pretty_print: true,
        ..Options::default()
    };

    encode(value, options).map_err(|error| CliError::Failed(error.to_string()))
}

/// The terminal report of one result: headline, measurements, warnings, caveats and the
/// hand-verify command. It never prints a score, grade or verdict.
fn render(result: &ProbeResult) -> String {
    let mut lines = vec![match result.status {
        ProbeStatus::Ok => result.headline.clone().unwrap_or_default(),
        ProbeStatus::Skipped => format!(
            "{}. Skipped: {}",
            result.name,
            result.skip_reason.clone().unwrap_or_default()
        ),
        ProbeStatus::Error => format!(
            "{}. Error: {}",
            result.name,
            result.skip_reason.clone().unwrap_or_default()
        ),
    }];

    if let Some(Value::Array(metrics)) = &result.metrics {
        let rows: Vec<(String, String)> = build_metric_rows(metrics)
            .into_iter()
            .map(|row| {
                let indent = if row.indent { "  " } else { "" };
                (format!("{indent}{}", row.label), row.value)
            })
            .collect();
        let width = rows
            .iter()
            .map(|(label, _)| label.chars().count())
            .chain(["Measurement".len()])
            .max()
            .unwrap_or(0);

        lines.push(format!("{:<width$}  Value", "Measurement"));
        for (label, value) in rows {
            lines.push(format!("{label:<width$}  {value}").trim_end().to_owned());
        }
    }

    lines.extend(
        result
            .warnings
            .iter()
            .map(|warning| format!("Warning: {warning}")),
    );
    lines.extend(
        result
            .caveats
            .iter()
            .map(|caveat| format!("Note: {caveat}")),
    );
    lines.push("  Hand-verify:".to_owned());
    lines.extend(
        result
            .hand_verify
            .split('\n')
            .map(|line| format!("  {line}")),
    );
    lines.push(String::new());

    lines.join("\n")
}
