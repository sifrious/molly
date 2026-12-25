//! Searches over text and lists that the caller supplies, saved as [`Search`] records.
//!
//! Each search also looks for a control in the same place and in the same way. The results
//! are only counted here. Somebody reads each one and adds a candidate to the search, and
//! until then [`Absence::existence`] stays unknown.

use crate::search::{Absence, Call, Control, Search, SearchKind};
use serde::{Deserialize, Serialize};
use std::fmt;

/// One file to search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceText {
    /// The path from the top of the repository.
    pub path: String,
    pub text: String,
}

/// Where a text search looks, and how.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TextScope {
    /// What the texts are, such as `src and tests`. It is saved with the search.
    pub name: String,
    /// File name endings to leave out, such as `svg` or `blade.php`.
    pub skip_types: Vec<String>,
    /// Whether upper and lower case count as the same.
    pub ignore_case: bool,
}

/// A line that contains the words.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hit {
    pub path: String,
    /// The line number, starting at 1.
    pub line: usize,
}

/// A saved text search, and the lines that somebody has to read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextResult {
    pub search: Search,
    /// Sorted by path and line.
    pub hits: Vec<Hit>,
}

/// Why a search was not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchError {
    /// This input is empty.
    Empty(&'static str),
    /// This input has a line break. Lines are searched one at a time, so it never matches.
    LineBreak(&'static str),
    /// The control is what the search looks for, so it says nothing about the search.
    ControlIsWanted,
}

impl fmt::Display for SearchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty(input) => write!(f, "{input} is empty"),
            Self::LineBreak(input) => write!(f, "{input} has a line break"),
            Self::ControlIsWanted => write!(f, "the control is the same as the wanted words"),
        }
    }
}

impl std::error::Error for SearchError {}

/// Finds each line that contains the words literally, then runs the same search for the
/// control. Space around the words and the control is ignored.
///
/// # Errors
/// When the words, the control or the scope name is empty, when the words or the control
/// have a line break, or when the control is the same as the words.
pub fn text_search(
    texts: &[SourceText],
    words: &str,
    scope: &TextScope,
    control: &str,
) -> Result<TextResult, SearchError> {
    let (words, control) = inputs(words, control, &scope.name)?;
    let (skipped, searched): (Vec<_>, Vec<_>) =
        texts.iter().partition(|text| is_skipped(&text.path, scope));
    let hits = hits(&searched, words, scope.ignore_case);
    let control_found = !self::hits(&searched, control, scope.ignore_case).is_empty();
    let tool = if scope.ignore_case {
        "text_search, ignoring case"
    } else {
        "text_search, exact case"
    };
    let mut cannot_see: Vec<String> = skipped.iter().map(|text| text.path.clone()).collect();
    cannot_see.sort();
    let search = Search {
        kind: SearchKind::Text,
        tool: tool.to_owned(),
        query: words.to_owned(),
        scope: scope.name.clone(),
        results: hits.len(),
        control: Some(Control {
            looked_for: control.to_owned(),
            found: control_found,
        }),
        cannot_see,
        candidates: Vec::new(),
    };
    Ok(TextResult { search, hits })
}

/// Looks for an entry in a list that is complete, such as the cases of an enum. The wanted
/// entry and the control must be written the way the list writes its entries.
///
/// # Errors
/// The same as for [`text_search`], with the name of the list as the scope.
pub fn closed_list(
    name: &str,
    entries: &[impl AsRef<str>],
    wanted: &str,
    control: &str,
) -> Result<Search, SearchError> {
    let (wanted, control) = inputs(wanted, control, name)?;
    let count = |sought: &str| {
        let entries = entries.iter().map(|entry| entry.as_ref().trim());
        entries.filter(|entry| *entry == sought).count()
    };
    Ok(Search {
        kind: SearchKind::ClosedList,
        tool: "closed_list".to_owned(),
        query: wanted.to_owned(),
        scope: name.to_owned(),
        results: count(wanted),
        control: Some(Control {
            looked_for: control.to_owned(),
            found: count(control) > 0,
        }),
        cannot_see: Vec::new(),
        candidates: Vec::new(),
    })
}

/// Puts the searches and the call for one behavior in a record. Ask the record for the
/// answer with [`Absence::existence`], and check it with [`Absence::check`].
#[must_use]
pub fn absence(behavior: &str, commit: &str, searches: Vec<Search>, call: Option<Call>) -> Absence {
    Absence {
        behavior: behavior.to_owned(),
        commit: commit.to_owned(),
        searches,
        call,
    }
}

/// The wanted words and the control without the space around them.
fn inputs<'a>(
    wanted: &'a str,
    control: &'a str,
    scope: &str,
) -> Result<(&'a str, &'a str), SearchError> {
    let (wanted, control) = (wanted.trim(), control.trim());
    for (name, text) in [("words", wanted), ("control", control), ("scope", scope)] {
        if text.trim().is_empty() {
            return Err(SearchError::Empty(name));
        }
    }
    for (name, text) in [("words", wanted), ("control", control)] {
        if text.contains(['\n', '\r']) {
            return Err(SearchError::LineBreak(name));
        }
    }
    if wanted.to_lowercase() == control.to_lowercase() {
        return Err(SearchError::ControlIsWanted);
    }
    Ok((wanted, control))
}

fn is_skipped(path: &str, scope: &TextScope) -> bool {
    let path = path.to_lowercase();
    let mut types = scope.skip_types.iter();
    types.any(|ending| {
        let ending = ending.trim().trim_start_matches('.').to_lowercase();
        !ending.is_empty() && path.ends_with(&format!(".{ending}"))
    })
}

fn hits(texts: &[&SourceText], words: &str, ignore_case: bool) -> Vec<Hit> {
    let folded = words.to_lowercase();
    let matches = |line: &str| {
        if ignore_case {
            line.to_lowercase().contains(&folded)
        } else {
            line.contains(words)
        }
    };
    let mut hits = Vec::new();
    for text in texts {
        let lines = text.text.lines().enumerate();
        hits.extend(lines.filter(|(_, line)| matches(line)).map(|(i, _)| Hit {
            path: text.path.clone(),
            line: i + 1,
        }));
    }
    hits.sort();
    hits
}
