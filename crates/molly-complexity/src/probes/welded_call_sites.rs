//! Port of `Probes/WeldedCallSitesProbe.php` (key `c2`).

use molly_phpjson::Value;

use crate::clever_config::CleverConfig;
use crate::probe::{Executed, ProbeContext, ProbeFailure, utf8};
use crate::report_value::{Object, count, list, text};
use crate::source_files::SourceFiles;
use crate::weld_scanner::{StaticKind, WeldScanner};

pub(crate) const PRINTS: &str = "Counts calls to constructors with literal class names and static method calls matched by the printed grep patterns. The report separates recognized facade calls from other static calls.";
pub(crate) const PAIRS_WITH: &str = "Constructor calls, static calls, and recognized facade calls.";
pub(crate) const CAVEATS: [&str; 2] = [
    "The constructor pattern excludes new static, variable class names, and fully qualified names with a leading backslash. Review the reported calls before deciding whether dependency injection would help.",
    "Laravel facades resolve services from the container. Facade calls remain in the static-call total and have a separate count. Eloquent static calls remain candidates unless recognized as facades.",
];

pub(crate) fn hand_verify(config: &CleverConfig) -> String {
    let paths = config.weld_paths.join(" ");

    format!(
        "grep -rE --include='*.php' -o 'new [A-Z][A-Za-z0-9_\\\\]*\\(' {paths} \\\n  | wc -l | xargs printf 'welded new: %s\\n'\ngrep -rE --include='*.php' -o '\\b[A-Z][A-Za-z0-9_]*::[a-zA-Z_]+\\(' {paths} \\\n  | grep -vE '(self|static|parent)::' | wc -l | xargs printf 'bare static calls: %s\\n'"
    )
}

pub(crate) fn execute(context: &ProbeContext<'_>) -> Result<Executed, ProbeFailure> {
    let config = context.config;
    let paths = &config.weld_paths;
    let found = context
        .files
        .files(paths, &["php".to_owned()])
        .map_err(ProbeFailure::Error)?;

    if found.files.is_empty() && found.missing.len() == paths.len() {
        return Ok(Executed::Skipped(
            "None of the configured paths exist.".to_owned(),
        ));
    }

    let scanner = WeldScanner::new().map_err(|error| ProbeFailure::Error(error.to_string()))?;
    let max_sites = config.max_sites;

    let (mut welded_new_total, mut bare_static_total, mut facade_count) = (0usize, 0usize, 0usize);
    let (mut files_scanned, mut unreadable) = (0usize, 0usize);
    let mut welded_new_sites: Vec<Value> = Vec::new();
    let mut bare_static_sites: Vec<Value> = Vec::new();
    let mut truncated = false;

    for absolute in &found.files {
        let Some(contents) = SourceFiles::read(absolute) else {
            unreadable += 1;
            continue;
        };

        files_scanned += 1;
        let relative = context.files.relative(absolute);
        let scan = scanner.scan(&contents, &config.extra_facades);

        welded_new_total += scan.welded_new.len();
        bare_static_total += scan.bare_static.len();

        for site in &scan.welded_new {
            if welded_new_sites.len() < max_sites {
                welded_new_sites.push(
                    Object::new()
                        .with("file", text(&utf8(&relative)?))
                        .with("line", count(site.line))
                        .with("match", text(&site.matched))
                        .build(),
                );
            } else {
                truncated = true;
            }
        }

        for site in &scan.bare_static {
            if site.kind == StaticKind::Facade {
                facade_count += 1;
            }

            if bare_static_sites.len() < max_sites {
                bare_static_sites.push(
                    Object::new()
                        .with("file", text(&utf8(&relative)?))
                        .with("line", count(site.line))
                        .with("match", text(&site.matched))
                        .with("class", text(&site.class))
                        .with("kind", text(site.kind.as_str()))
                        .build(),
                );
            } else {
                truncated = true;
            }
        }
    }

    let mut warnings: Vec<String> = found
        .missing
        .iter()
        .map(|path| format!("Configured path does not exist: {path}"))
        .collect();
    if unreadable > 0 {
        warnings.push(format!("{unreadable} unreadable or binary files skipped"));
    }

    Ok(Executed::Ok {
        metrics: Object::new()
            .with("welded_new", count(welded_new_total))
            .with("bare_static_total", count(bare_static_total))
            .with("bare_static_facades", count(facade_count))
            .with(
                "bare_static_candidates",
                count(bare_static_total.saturating_sub(facade_count)),
            )
            .with("files_scanned", count(files_scanned))
            .with("welded_new_sites", list(welded_new_sites))
            .with("bare_static_sites", list(bare_static_sites))
            .with("sites_truncated", Value::Bool(truncated))
            .build(),
        headline: format!("welded new: {welded_new_total} / bare static calls: {bare_static_total}"),
        notes: vec![
            "The grep pattern misses constructor calls with a leading backslash, such as new \\App\\Foo(. The probe uses the same pattern.".to_owned(),
            "Matches inside comments and strings are counted; grep counts them too.".to_owned(),
            "The facade split is presented alongside the grep totals, never subtracted from them.".to_owned(),
        ],
        warnings,
    })
}
