//! Saved searches, and the record that says whether something exists.
//!
//! "We did not find it" becomes "it does not exist" only when the search was able to find
//! it. Each search therefore has a control: something of the same kind that is known to
//! exist. A search that misses its control says nothing about what else it missed.

use crate::claim::Citation;
use crate::digest::is_commit;
use crate::gaps::Gaps;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What was searched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SearchKind {
    /// A list that is complete, such as a route list or the cases of an enum.
    ClosedList,
    Text,
    History,
    Graph,
    /// Ranked by meaning. It can add candidates and can never show absence.
    Semantic,
}

/// Something known to exist that the same search should find.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Control {
    pub looked_for: String,
    pub found: bool,
}

/// How a search result compares with the behavior that was looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Match {
    Same,
    Partial,
    Different,
}

/// A search result that somebody read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    pub is: Match,
    pub citation: Citation,
}

/// One query, saved so that no step repeats it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Search {
    pub kind: SearchKind,
    pub tool: String,
    pub query: String,
    pub scope: String,
    pub results: usize,
    #[serde(default)]
    pub control: Option<Control>,
    /// What this search cannot see, such as a file type that it skips.
    #[serde(default)]
    pub cannot_see: Vec<String>,
    /// The results that were read.
    #[serde(default)]
    pub candidates: Vec<Candidate>,
}

impl Search {
    /// Whether the search found its control. Only then does an empty result count.
    #[must_use]
    pub fn control_held(&self) -> bool {
        self.control.as_ref().is_some_and(|control| control.found)
    }

    /// Whether somebody read every result. The same result listed twice counts once.
    fn all_read(&self) -> bool {
        let mut read: Vec<&Citation> = Vec::new();
        for candidate in &self.candidates {
            if !read.contains(&&candidate.citation) {
                read.push(&candidate.citation);
            }
        }
        read.len() >= self.results
    }

    fn shows_absence(&self) -> bool {
        use SearchKind::{ClosedList, History, Text};
        self.control_held() && matches!(self.kind, ClosedList | Text | History)
    }

    /// Checks that the query is saved in full and that it found its control.
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        self.check_query(field, gaps);
        let why = match &self.control {
            None => "the search has no control",
            Some(_) => "the search missed its control",
        };
        gaps.need(self.control_held(), format!("{field}.control"), why);
    }

    fn check_query(&self, field: &str, gaps: &mut Gaps<'_>) {
        gaps.text(format!("{field}.tool"), &self.tool);
        gaps.text(format!("{field}.query"), &self.query);
        gaps.text(format!("{field}.scope"), &self.scope);
    }
}

/// What happened when the behavior was called.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Call {
    /// The call ran and the behavior was not there.
    MissingBehavior,
    /// The call could not run, so it shows nothing.
    BootstrapError,
    /// The behavior was there.
    Worked,
}

/// Whether a behavior exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Existence {
    Exists,
    PartlyExists,
    Absent,
    Unknown,
}

/// The searches behind a claim that something is missing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Absence {
    /// The behavior, described without a name: actor, motion, condition and result.
    pub behavior: String,
    /// The commit that was searched. The record says nothing about another commit.
    pub commit: String,
    pub searches: Vec<Search>,
    #[serde(default)]
    pub call: Option<Call>,
}

impl Absence {
    /// The answer that the searches allow.
    ///
    /// A match wins, whichever search found it. Without one, the answer is `absent` only when
    /// a closed list, a text search or a history search found its control, every result was
    /// read, and calling the behavior failed because it is missing.
    #[must_use]
    pub fn existence(&self) -> Existence {
        let has = |wanted: Match| {
            let mut read = self.searches.iter().flat_map(|search| &search.candidates);
            read.any(|candidate| candidate.is == wanted)
        };
        if self.call == Some(Call::Worked) || has(Match::Same) {
            return Existence::Exists;
        }
        let settled = self.searches.iter().any(Search::shows_absence)
            && self.searches.iter().all(Search::all_read)
            && self.call == Some(Call::MissingBehavior);
        match (settled, has(Match::Partial)) {
            (false, _) => Existence::Unknown,
            (true, true) => Existence::PartlyExists,
            (true, false) => Existence::Absent,
        }
    }

    /// Whether new code may be written for the behavior.
    #[must_use]
    pub fn allows_new_code(&self) -> bool {
        use Existence::{Absent, PartlyExists};
        matches!(self.existence(), Absent | PartlyExists)
    }

    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        gaps.text(format!("{field}.behavior"), &self.behavior);
        let commit = is_commit(&self.commit);
        gaps.need(commit, format!("{field}.commit"), "not a full commit id");
        gaps.some(format!("{field}.searches"), &self.searches);
        for (i, search) in self.searches.iter().enumerate() {
            search.check_query(&format!("{field}.searches[{i}]"), gaps);
            for candidate in &search.candidates {
                let place = format!("{field}.searches[{i}].candidates");
                gaps.citation(place, Some(&candidate.citation));
            }
        }
        let known = self.existence() != Existence::Unknown;
        let why = "the searches cannot tell whether it exists";
        gaps.need(known, field, why);
    }
}
