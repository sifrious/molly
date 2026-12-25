//! Port of `Probes/LonelyFilesProbe.php` (key `c3`).

use std::cmp::Reverse;

use molly_phpjson::Value;

use crate::git_status::GitStatus;
use crate::line_classifier::count_lines;
use crate::name_only_log::aggregate_name_only_log_bytes;
use crate::php_text;
use crate::probe::{Executed, ProbeContext, ProbeFailure, utf8};
use crate::report_value::{Object, count, int, list, text};
use crate::source_files::SourceFiles;

pub(crate) const PRINTS: &str = "Lists PHP files with exactly one recorded author, ordered by the number of commits that changed each file. The configured minimum line count and list limit apply.";
pub(crate) const PAIRS_WITH: &str =
    "Commit counts and current code lines for files with one recorded author.";
pub(crate) const CAVEATS: [&str; 2] = [
    "One author can mean a new file or a small change history. The minimum line count excludes small files but does not establish a maintenance problem.",
    "Git history must be available in the measured workspace. Merge commits are excluded.",
];
pub(crate) const HAND_VERIFY: &str = "git log --no-merges --relative --pretty=format:'@%an' --name-only -- '*.php' \\\n  | awk '/^@/ {au=substr($0,2); next}\n         NF {ch[$0]++; if (!seen[$0\",\"au]++) auth[$0]++}\n         END {for (f in ch) if (auth[f]==1) print ch[f], f}' \\\n  | sort -rn | head";

struct Lonely {
    path: Vec<u8>,
    commits: usize,
    author: Vec<u8>,
    code_lines: u64,
}

pub(crate) fn execute(context: &ProbeContext<'_>) -> Result<Executed, ProbeFailure> {
    let status = context.git.preflight();
    if status != GitStatus::Ok {
        return Ok(Executed::Skipped(
            status.skip_reason().unwrap_or_default().to_owned(),
        ));
    }

    let Some(output) = context
        .git
        .log(&["--pretty=format:@%an", "--name-only", "--", "*.php"])
    else {
        return Err(ProbeFailure::Error(
            "Git log failed after the repository checks passed.".to_owned(),
        ));
    };

    let aggregate = aggregate_name_only_log_bytes(&output);
    let min_lines = context.config.lonely_min_lines;
    let limit = context.config.lonely_limit;
    let root = php_text::rtrim_slashes(&context.config.root);

    let mut lonely: Vec<Lonely> = Vec::new();
    let (mut lonely_total, mut filtered_missing, mut filtered_tiny) = (0usize, 0usize, 0usize);

    for entry in &aggregate.per_file {
        let [author] = entry.authors.as_slice() else {
            continue;
        };

        lonely_total += 1;
        let mut absolute = format!("{root}/").into_bytes();
        absolute.extend_from_slice(&entry.path);

        let Some(contents) = SourceFiles::read(&absolute) else {
            filtered_missing += 1;
            continue;
        };

        let extension = SourceFiles::extension_of(&entry.path);
        let code_lines = count_lines(&contents, &String::from_utf8_lossy(&extension)).code;

        if code_lines < min_lines {
            filtered_tiny += 1;
            continue;
        }

        lonely.push(Lonely {
            path: entry.path.clone(),
            commits: entry.touches,
            author: author.clone(),
            code_lines,
        });
    }

    // commits descending, code lines descending, path ascending; `usort` is stable in PHP 8.
    lonely.sort_by(|left, right| {
        (Reverse(left.commits), Reverse(left.code_lines), &left.path).cmp(&(
            Reverse(right.commits),
            Reverse(right.code_lines),
            &right.path,
        ))
    });

    let mut top: Vec<Value> = Vec::new();
    for item in lonely.iter().take(limit) {
        top.push(
            Object::new()
                .with("path", text(&utf8(&item.path)?))
                .with("commits", count(item.commits))
                .with("author", text(&utf8(&item.author)?))
                .with("code_lines", int(item.code_lines))
                .build(),
        );
    }

    let warnings = if context.git.is_shallow() {
        vec!["The shallow clone contains partial history. Commit and author counts may omit earlier changes.".to_owned()]
    } else {
        Vec::new()
    };

    let files_with_history = aggregate.per_file.len();

    Ok(Executed::Ok {
        metrics: Object::new()
            .with("top", list(top))
            .with("files_with_history", count(files_with_history))
            .with("lonely_total", count(lonely_total))
            .with("filtered_missing", count(filtered_missing))
            .with("filtered_tiny", count(filtered_tiny))
            .with("min_lines", int(min_lines))
            .with("limit", count(limit))
            .build(),
        headline: format!(
            "lonely files: {lonely_total} of {files_with_history} churned php files have exactly one author"
        ),
        notes: vec![
            "The shell command lists up to ten files without checking current size. The probe applies the configured list limit and excludes missing, unreadable, binary, and undersized files.".to_owned(),
            "Author names use the exact %an value from Git. Different spellings count as different authors in both the probe and shell command.".to_owned(),
            "Runs git with -c core.quotepath=off so non-ASCII paths arrive unescaped; the one-liner does not pass that flag.".to_owned(),
        ],
        warnings,
    })
}
