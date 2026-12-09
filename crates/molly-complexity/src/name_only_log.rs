//! Port of `src/Complexity/Support/NameOnlyLogParser.php`.
//!
//! Parses `git log --pretty=format:@%X --name-only` output: a line starting with `@` marks a
//! commit (the rest of the line is the marker, an author name or hash), and every other non-empty
//! line is a touched path. A path that literally starts with `@` is misread as a commit, exactly
//! like the PHP class; that ambiguity is documented, not fixed.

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

/// Aggregate name-only git log output the way PHP's `NameOnlyLogParser::aggregate` does.
pub fn aggregate_name_only_log(_output: &str) -> LogAggregate {
    todo!("MME-9510 loop task clever-name-only-log")
}
