//! Port of `Probes/OwnedDiffProbe.php` (key `c1`).

use std::collections::HashMap;

use molly_phpjson::{Array, Value, key_from_str};

use crate::clever_config::CleverConfig;
use crate::line_classifier::count_lines;
use crate::php_text;
use crate::probe::{Executed, ProbeContext, ProbeFailure, utf8};
use crate::report_value::{Object, int, texts};
use crate::source_files::SourceFiles;

pub(crate) const PRINTS: &str = "Counts code, comment, and blank lines in the configured application paths. The report includes file totals and breakdowns by path and extension.";
pub(crate) const PAIRS_WITH: &str = "Code lines and file counts by path and extension.";
pub(crate) const CAVEATS: [&str; 2] = [
    "Compare the count with a fresh Laravel application using the same directory list to estimate lines added beyond the application skeleton.",
    "Set molly-complexity.owned_diff.paths to the directories that contain application code. Line counts do not establish design quality.",
];
const CLASSIFIER_NOTE: &str = "Line classification uses text patterns rather than a PHP parser. Comment markers in strings and heredocs can change the counts. The classifier treats PHP 8 attributes as comments to match cloc. Counts can differ from cloc.";

pub(crate) fn hand_verify(config: &CleverConfig) -> String {
    let paths = config.owned_paths.join(" ");

    format!(
        "cloc --json {paths} \\\n  | php -r '$s=json_decode(stream_get_contents(STDIN))->SUM;\n      printf(\"owned diff: %d lines across %d files\\n\",$s->code,$s->nFiles);'"
    )
}

/// Lines and files for one report row. Rows keep the order in which their key first appeared.
#[derive(Default)]
struct Tallies {
    rows: Vec<(Vec<u8>, Tally)>,
    index: HashMap<Vec<u8>, usize>,
}

#[derive(Default)]
struct Tally {
    code_lines: u64,
    files: u64,
}

impl Tallies {
    fn add(&mut self, key: &[u8], code_lines: u64) {
        let position = match self.index.get(key) {
            Some(position) => *position,
            None => {
                self.rows.push((key.to_vec(), Tally::default()));
                self.index.insert(key.to_vec(), self.rows.len() - 1);
                self.rows.len() - 1
            }
        };
        if let Some((_, tally)) = self.rows.get_mut(position) {
            tally.code_lines += code_lines;
            tally.files += 1;
        }
    }

    fn into_value(self) -> Result<Value, ProbeFailure> {
        let mut array = Array::new();
        for (key, tally) in &self.rows {
            array.set(
                key_from_str(&utf8(key)?),
                Object::new()
                    .with("code_lines", int(tally.code_lines))
                    .with("files", int(tally.files))
                    .build(),
            );
        }

        Ok(Value::Array(array))
    }
}

pub(crate) fn execute(context: &ProbeContext<'_>) -> Result<Executed, ProbeFailure> {
    let config = context.config;
    let paths = &config.owned_paths;
    let found = context
        .files
        .files(paths, &config.owned_extensions)
        .map_err(ProbeFailure::Error)?;

    if found.files.is_empty() && found.missing.len() == paths.len() {
        return Ok(Executed::Skipped(
            "None of the configured paths exist.".to_owned(),
        ));
    }

    let (mut code, mut comment, mut blank) = (0u64, 0u64, 0u64);
    let mut file_count = 0u64;
    let mut unreadable = 0usize;
    let mut by_path = Tallies::default();
    let mut by_extension = Tallies::default();

    for absolute in &found.files {
        let Some(contents) = SourceFiles::read(absolute) else {
            unreadable += 1;
            continue;
        };

        let relative = context.files.relative(absolute);
        let extension = SourceFiles::extension_of(absolute);
        let counts = count_lines(&contents, &String::from_utf8_lossy(&extension));

        file_count += 1;
        code += counts.code;
        comment += counts.comment;
        blank += counts.blank;

        by_path.add(&configured_path_for(&relative, paths), counts.code);
        by_extension.add(&extension, counts.code);
    }

    // `uasort` is stable in PHP 8, and so is `sort_by`.
    by_extension
        .rows
        .sort_by_key(|(_, tally)| std::cmp::Reverse(tally.code_lines));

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
            .with("code_lines", int(code))
            .with("comment_lines", int(comment))
            .with("blank_lines", int(blank))
            .with("files", int(file_count))
            .with("by_path", by_path.into_value()?)
            .with("by_extension", by_extension.into_value()?)
            .with("paths", texts(paths))
            .build(),
        headline: format!("owned diff: {code} lines across {file_count} files"),
        notes: vec![CLASSIFIER_NOTE.to_owned()],
        warnings,
    })
}

/// The first configured path the file is, or is under; otherwise the file's directory.
fn configured_path_for(relative: &[u8], paths: &[String]) -> Vec<u8> {
    for path in paths {
        let bytes = path.as_bytes();
        let under = relative
            .strip_prefix(bytes)
            .is_some_and(|rest| rest.starts_with(b"/"));
        if relative == bytes || under {
            return bytes.to_vec();
        }
    }

    php_text::dirname_bytes(relative)
}
