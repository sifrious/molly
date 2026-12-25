//! Port of `src/Complexity/Support/NameOnlyLogParser.php`.
//!
//! Parses `git log --pretty=format:@%X --name-only` output: a line starting with `@` marks a
//! commit (the rest of the line is the marker, an author name or hash), and every other non-empty
//! line is a touched path. A path that literally starts with `@` is misread as a commit, exactly
//! like the PHP class; that ambiguity is documented, not fixed.
//!
//! Git paths are bytes, so the parser has a byte form ([`aggregate_name_only_log_bytes`]) that the
//! probes use and a `&str` form ([`aggregate_name_only_log`]) over the same code.

use std::collections::{HashMap, HashSet};

/// One touched path: how many commits touched it and which markers touched it, first seen first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTouches {
    pub path: String,
    pub touches: usize,
    pub authors: Vec<String>,
}

/// The commit count and the touched paths in first-seen order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogAggregate {
    pub commits: usize,
    pub per_file: Vec<FileTouches>,
}

/// [`FileTouches`] for byte paths and markers, which need not be UTF-8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ByteFileTouches {
    pub path: Vec<u8>,
    pub touches: usize,
    pub authors: Vec<Vec<u8>>,
}

/// [`LogAggregate`] for byte paths and markers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ByteLogAggregate {
    pub commits: usize,
    pub per_file: Vec<ByteFileTouches>,
}

/// Aggregate name-only git log output the way PHP's `NameOnlyLogParser::aggregate` does.
pub fn aggregate_name_only_log(output: &str) -> LogAggregate {
    let aggregate = aggregate_name_only_log_bytes(output.as_bytes());
    // Every slice is cut at ASCII bytes of a valid `&str`, so each one is valid UTF-8.
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();

    LogAggregate {
        commits: aggregate.commits,
        per_file: aggregate
            .per_file
            .iter()
            .map(|file| FileTouches {
                path: text(&file.path),
                touches: file.touches,
                authors: file.authors.iter().map(|author| text(author)).collect(),
            })
            .collect(),
    }
}

/// [`aggregate_name_only_log`] over raw git output bytes.
pub fn aggregate_name_only_log_bytes(output: &[u8]) -> ByteLogAggregate {
    let mut commits = 0usize;
    let mut marker: &[u8] = b"";
    let mut per_file: Vec<ByteFileTouches> = Vec::new();
    // Hash lookups keep this linear in the log size (PHP's arrays are hash maps too);
    // `per_file` stays the first-seen order.
    let mut index_of: HashMap<&[u8], usize> = HashMap::new();
    let mut seen_authors: HashSet<(usize, &[u8])> = HashSet::new();

    for raw_line in output.split(|byte| *byte == b'\n') {
        let mut line = raw_line;
        while let Some(rest) = line.strip_suffix(b"\r") {
            line = rest;
        }
        let Some((first, rest)) = line.split_first() else {
            continue;
        };
        if *first == b'@' {
            commits += 1;
            marker = rest;
        } else {
            let idx = *index_of.entry(line).or_insert_with(|| {
                per_file.push(ByteFileTouches {
                    path: line.to_vec(),
                    touches: 0,
                    authors: Vec::new(),
                });
                per_file.len() - 1
            });
            if let Some(file) = per_file.get_mut(idx) {
                file.touches += 1;
                if seen_authors.insert((idx, marker)) {
                    file.authors.push(marker.to_vec());
                }
            }
        }
    }

    ByteLogAggregate { commits, per_file }
}
