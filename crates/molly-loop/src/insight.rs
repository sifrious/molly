//! What a run taught, linked to the code or situation where the next run will look.
//!
//! An insight is found again only through its link, so one without a usable link is not
//! saved.

use crate::claim::{Claim, Context, is_repo_path};
use crate::gaps::{Gaps, Missing};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The most sentences that an insight may have.
const MAX_SENTENCES: usize = 2;

/// Where an insight applies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Link {
    Code {
        /// The path from the top of the repository.
        path: String,
        /// The function, class, heading or entry in that file.
        symbol: String,
    },
    /// A situation in plain words, such as "a button is clicked twice".
    Situation { text: String },
}

impl Link {
    /// Whether a later search can find an insight through this link.
    #[must_use]
    pub fn is_usable(&self) -> bool {
        match self {
            Self::Code { path, symbol } => is_repo_path(path) && !symbol.trim().is_empty(),
            Self::Situation { text } => words(text).next().is_some(),
        }
    }

    fn is_code(&self, wanted_path: &str, wanted_symbol: &str) -> bool {
        matches!(self, Self::Code { path, symbol }
            if path == wanted_path && symbol == wanted_symbol)
    }

    fn has_words(&self, wanted: &[String]) -> bool {
        let Self::Situation { text } = self else {
            return false;
        };
        let here: Vec<String> = words(text).collect();
        wanted.iter().all(|word| here.contains(word))
    }
}

/// Something that the investigation taught and that the fix does not show.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Insight {
    /// One or two sentences.
    pub text: String,
    pub evidence: Claim,
    pub applies_to: Vec<Link>,
    /// Whether it is still true after the change. A search returns only those that are.
    pub still_holds: bool,
}

impl Insight {
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        gaps.text(format!("{field}.text"), &self.text);
        let short = sentences(&self.text) <= MAX_SENTENCES;
        gaps.need(short, format!("{field}.text"), "more than two sentences");
        gaps.supported(format!("{field}.evidence"), &self.evidence);
        let linked = self.applies_to.iter().any(Link::is_usable);
        let why = "no usable link to code or a situation";
        gaps.need(linked, format!("{field}.applies_to"), why);
    }
}

/// The saved insights, in the order in which they were saved.
///
/// Loading a stored list does not check it again, because the evidence was checked against
/// the run that saved it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Insights {
    saved: Vec<Insight>,
}

impl Insights {
    /// Saves an insight that passes its check. An exact repeat changes nothing.
    ///
    /// # Errors
    /// Everything that the insight lacks. Nothing is saved then.
    pub fn save(&mut self, insight: Insight, context: Context<'_>) -> Result<(), Vec<Missing>> {
        let mut gaps = Gaps::new(context);
        insight.check("insight", &mut gaps);
        let missing = gaps.into_list();
        if !missing.is_empty() {
            return Err(missing);
        }
        if !self.saved.contains(&insight) {
            self.saved.push(insight);
        }
        Ok(())
    }

    /// The insights that still hold for exactly this path and symbol, in saved order.
    #[must_use]
    pub fn find_code(&self, path: &str, symbol: &str) -> Vec<&Insight> {
        self.holding(|link| link.is_code(path, symbol))
    }

    /// The insights that still hold for a situation that has all of these words, in saved
    /// order. Upper and lower case are the same, and only whole words match. A search
    /// without a word finds nothing.
    #[must_use]
    pub fn find_situation(&self, words: &str) -> Vec<&Insight> {
        let wanted: Vec<String> = self::words(words).collect();
        if wanted.is_empty() {
            return Vec::new();
        }
        self.holding(|link| link.has_words(&wanted))
    }

    fn holding(&self, applies: impl Fn(&Link) -> bool) -> Vec<&Insight> {
        let holds = |insight: &&Insight| insight.still_holds;
        let linked = |insight: &&Insight| insight.applies_to.iter().any(&applies);
        self.saved.iter().filter(holds).filter(linked).collect()
    }
}

/// The words of a text in lower case, without punctuation.
fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
}

/// Counts sentences. A sentence ends at a word that ends in `.`, `!` or `?`, with or without
/// a closing quote or bracket after it, and at the end of the text. A dot inside a word, as
/// in `src/queue.rs`, ends nothing. An abbreviation such as `etc.` counts as an end.
fn sentences(text: &str) -> usize {
    let ends = |word: &str| {
        word.trim_end_matches(['"', '\'', ')', ']', '`', '”', '’'])
            .ends_with(['.', '!', '?'])
    };
    let ended = text.split_whitespace().filter(|word| ends(word)).count();
    let open = text.split_whitespace().last().is_some_and(|w| !ends(w));
    ended + usize::from(open)
}
