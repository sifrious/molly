//! `tidy` cleans up a list of names, one per line. Standalone fixture `normalize-sort`,
//! version 1.

use std::io;
use std::path::Path;

/// The cleaned list: every name trimmed, its inner runs of white space collapsed to one
/// space and lowercased, blank lines and repeated names dropped, sorted, one name per line
/// with a newline after the last.
pub fn normalize(text: &str) -> String {
    let mut names: Vec<String> = text
        .lines()
        .map(|line| {
            line.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        })
        .filter(|name| !name.is_empty())
        .collect();
    names.sort();
    names.dedup();
    let mut out = String::new();
    for name in names {
        out.push_str(&name);
        out.push('\n');
    }
    out
}

/// Reads `input`, writes the cleaned list to `output`, and leaves `input` as it is.
pub fn tidy_file(input: &Path, output: &Path) -> io::Result<()> {
    let text = std::fs::read_to_string(input)?;
    std::fs::write(output, normalize(&text))
}
