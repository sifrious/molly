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
pub fn aggregate_name_only_log(output: &str) -> LogAggregate {
    let mut commits = 0usize;
    let mut marker = String::new();
    let mut per_file: Vec<FileTouches> = Vec::new();

    for raw_line in output.split('\n') {
        if raw_line.is_empty() {
            continue;
        }
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix('@') {
            commits += 1;
            marker = rest.to_string();
        } else {
            let path = line.to_string();
            let idx = match per_file.iter().position(|f| f.path == path) {
                Some(i) => i,
                None => {
                    per_file.push(FileTouches {
                        path: path.clone(),
                        touches: 0,
                        authors: Vec::new(),
                    });
                    per_file.len() - 1
                }
            };
            let file = &mut per_file[idx];
            file.touches += 1;
            if !file.authors.contains(&marker) {
                file.authors.push(marker.clone());
            }
        }
    }

    LogAggregate { commits, per_file }
}
