//! Port of `Probes/HotspotsProbe.php` (key `c4`).

use std::cmp::Reverse;

use molly_phpjson::Value;

use crate::clever_config::CleverConfig;
use crate::git_status::GitStatus;
use crate::line_classifier::count_lines;
use crate::name_only_log::aggregate_name_only_log_bytes;
use crate::php_text;
use crate::probe::{Executed, ProbeContext, ProbeFailure, utf8};
use crate::report_value::{Object, count, int, list, optional_text, text};
use crate::source_files::SourceFiles;

pub(crate) const PRINTS: &str = "Lists commit counts alongside current code lines for frequently changed PHP files in the configured application paths. The report keeps both measurements separate.";
pub(crate) const PAIRS_WITH: &str = "Commit counts and current code lines by file.";
pub(crate) const CAVEATS: [&str; 3] = [
    "File size and change frequency describe different properties. The report does not multiply the measurements or produce a complexity score.",
    "Churn counts commits that touch a path, not the number of changed lines. The scan does not follow files across renames.",
    "Current line counts describe the working tree. Commit counts describe the configured history period, including commits made before a file became smaller.",
];
const LOC_AXIS_DEFENSE: &str =
    "Code lines measure current file size. The probe does not calculate cyclomatic complexity.";

pub(crate) fn hand_verify(config: &CleverConfig) -> String {
    let since_flag = config
        .churn_since
        .as_deref()
        .map_or_else(String::new, |since| format!(" --since='{since}'"));
    let limit = config.churn_limit;

    format!(
        "git log --no-merges --relative{since_flag} --pretty=format: --name-only -- '*.php' \\\n  | awk 'NF {{ch[$0]++}} END {{for (f in ch) print ch[f], f}}' \\\n  | sort -rn | head -{limit}"
    )
}

pub(crate) fn execute(context: &ProbeContext<'_>) -> Result<Executed, ProbeFailure> {
    let status = context.git.preflight();
    if status != GitStatus::Ok {
        return Ok(Executed::Skipped(
            status.skip_reason().unwrap_or_default().to_owned(),
        ));
    }

    let config = context.config;
    let since = config.churn_since.as_deref();
    let since_argument = since.map(|since| format!("--since={since}"));

    let mut arguments: Vec<&str> = Vec::new();
    if let Some(argument) = &since_argument {
        arguments.push(argument);
    }
    arguments.extend(["--pretty=format:@%H", "--name-only", "--", "*.php"]);

    let Some(output) = context.git.log(&arguments) else {
        return Err(ProbeFailure::Error(
            "Git log failed after the repository checks passed.".to_owned(),
        ));
    };

    let aggregate = aggregate_name_only_log_bytes(&output);
    let limit = config.churn_limit;
    let root = php_text::rtrim_slashes(&config.root);

    // `arsort` is stable in PHP 8, and so is `sort_by`.
    let mut touched: Vec<(&[u8], usize)> = aggregate
        .per_file
        .iter()
        .filter(|entry| within_owned_paths(&entry.path, &config.owned_paths))
        .map(|entry| (entry.path.as_slice(), entry.touches))
        .collect();
    touched.sort_by_key(|(_, churn)| Reverse(*churn));

    let mut points: Vec<Value> = Vec::new();
    let mut missing_on_disk = 0usize;

    for (path, churn) in touched {
        if points.len() >= limit {
            break;
        }

        let mut absolute = format!("{root}/").into_bytes();
        absolute.extend_from_slice(path);

        let Some(contents) = SourceFiles::read(&absolute) else {
            missing_on_disk += 1;
            continue;
        };

        let extension = SourceFiles::extension_of(path);
        let code_lines = count_lines(&contents, &String::from_utf8_lossy(&extension)).code;

        points.push(
            Object::new()
                .with("path", text(&utf8(path)?))
                .with("churn", count(churn))
                .with("code_lines", int(code_lines))
                .build(),
        );
    }

    let warnings = if context.git.is_shallow() {
        vec!["The shallow clone contains partial history. Commit and author counts may omit earlier changes.".to_owned()]
    } else {
        Vec::new()
    };

    let headline = format!(
        "hotspots: churn x lines for the {} most-churned php files since {}",
        points.len(),
        since.unwrap_or("the beginning of history"),
    );

    Ok(Executed::Ok {
        metrics: Object::new()
            .with("since", optional_text(since))
            .with("commits_scanned", count(aggregate.commits))
            .with("files_touched", count(aggregate.per_file.len()))
            .with("points", list(points))
            .with("files_missing_on_disk", count(missing_on_disk))
            .with("limit", count(limit))
            .with("loc_axis_defense", text(LOC_AXIS_DEFENSE))
            .build(),
        headline,
        notes: vec![
            "The probe includes only files within molly-complexity.owned_diff.paths. The shell command lists every PHP file under the measured root.".to_owned(),
            "Runs git with -c core.quotepath=off so non-ASCII paths arrive unescaped; the one-liner does not pass that flag.".to_owned(),
        ],
        warnings,
    })
}

fn within_owned_paths(path: &[u8], owned_paths: &[String]) -> bool {
    owned_paths.iter().any(|owned| {
        let owned = owned.as_bytes();
        path == owned
            || path
                .strip_prefix(owned)
                .is_some_and(|rest| rest.starts_with(b"/"))
    })
}
