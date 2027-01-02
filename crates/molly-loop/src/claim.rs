//! Graded claims, and the pinned citations that back them.

use crate::change::ChangeRecord;
use crate::digest::{is_commit, is_sha256};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Text that backs a claim, pinned so that a later reader can tell whether it changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Citation {
    /// Text in a repository: code, documentation, a test or a stored capture.
    Text {
        /// The path from the top of the repository.
        path: String,
        /// The function, class, heading or entry in that file.
        symbol: String,
        commit: String,
        /// The SHA-256 of the cited text.
        sha256: String,
    },
    /// Words of the original signal.
    Signal {
        /// The id of the change record.
        change: String,
        /// The words, exactly as the signal has them.
        quote: String,
    },
}

/// The digest that a cited text has now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurrentText {
    pub path: String,
    pub symbol: String,
    /// `None` when the path or symbol is gone.
    pub sha256: Option<String>,
}

/// What the claims of a run are checked against.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    pub change: &'a ChangeRecord,
    /// The cited texts on the base branch, without the change that this run makes.
    pub current: &'a [CurrentText],
}

/// Why a citation or a claim cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unusable {
    Unknown(String),
    Assumed,
    NoCitation,
    /// The citation is not well formed. The text names the field.
    Malformed(&'static str),
    /// The cited text changed or is gone.
    Stale(String),
    /// Nobody gave the current digest of the cited text.
    Unchecked(String),
    /// The quoted words are not in the signal of this run.
    NotInSignal,
}

impl fmt::Display for Unusable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(reason) => write!(f, "unknown: {reason}"),
            Self::Assumed => write!(f, "assumed, and an assumption supports nothing"),
            Self::NoCitation => write!(f, "no citation"),
            Self::Malformed(field) => write!(f, "the citation has no valid {field}"),
            Self::Stale(cited) => write!(f, "stale citation: {cited}"),
            Self::Unchecked(cited) => write!(f, "citation not checked: {cited}"),
            Self::NotInSignal => write!(f, "the quoted words are not in the signal"),
        }
    }
}

impl Citation {
    /// Checks the citation against the signal, or against the text as it is now.
    ///
    /// # Errors
    /// When the citation is malformed, stale or unchecked, or misquotes the signal.
    pub fn check(&self, context: Context<'_>) -> Result<(), Unusable> {
        match self {
            Self::Signal { change, quote } => {
                let quoted = !quote.trim().is_empty() && context.change.signal().contains(quote);
                if change == context.change.id() && quoted {
                    Ok(())
                } else {
                    Err(Unusable::NotInSignal)
                }
            }
            Self::Text {
                path,
                symbol,
                commit,
                sha256,
            } => {
                well_formed(path, symbol, commit, sha256)?;
                let cited = format!("{path} {symbol}");
                let here = |text: &&CurrentText| text.path == *path && text.symbol == *symbol;
                let mut now = context.current.iter().filter(here).peekable();
                if now.peek().is_none() {
                    return Err(Unusable::Unchecked(cited));
                }
                // Two answers for one text cannot both be right, so neither counts.
                if now.all(|text| text.sha256.as_ref() == Some(sha256)) {
                    Ok(())
                } else {
                    Err(Unusable::Stale(cited))
                }
            }
        }
    }

    /// Whether the citation is filled in. It says nothing about whether the text changed.
    #[must_use]
    pub fn is_well_formed(&self) -> bool {
        match self {
            Self::Signal { change, quote } => is_sha256(change) && !quote.trim().is_empty(),
            Self::Text {
                path,
                symbol,
                commit,
                sha256,
            } => well_formed(path, symbol, commit, sha256).is_ok(),
        }
    }

    /// The path of a citation of repository text.
    #[must_use]
    pub fn path(&self) -> Option<&str> {
        match self {
            Self::Text { path, .. } => Some(path),
            Self::Signal { .. } => None,
        }
    }
}

fn well_formed(path: &str, symbol: &str, commit: &str, sha256: &str) -> Result<(), Unusable> {
    if !is_repo_path(path) {
        return Err(Unusable::Malformed("path"));
    }
    if symbol.trim().is_empty() {
        return Err(Unusable::Malformed("symbol"));
    }
    if !is_commit(commit) {
        return Err(Unusable::Malformed("commit"));
    }
    if !is_sha256(sha256) {
        return Err(Unusable::Malformed("sha256"));
    }
    Ok(())
}

/// Whether the text is a path from the top of a repository, with no `.` or `..` segment.
#[must_use]
pub fn is_repo_path(path: &str) -> bool {
    let good = |segment: &str| !matches!(segment, "" | "." | "..");
    !path.contains(['\\', '\0', '\n']) && path.split('/').all(good)
}

/// One thing that a record says, and how it is known.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "grade", rename_all = "snake_case", deny_unknown_fields)]
pub enum Claim {
    /// Somebody or something saw it.
    Observed {
        text: String,
        citations: Vec<Citation>,
    },
    /// It follows from what was seen.
    Inferred {
        text: String,
        citations: Vec<Citation>,
    },
    /// Nobody has shown it. An assumed claim supports nothing.
    Assumed { text: String },
    /// Nobody can cite an answer. The reason says what was tried or who might know.
    Unknown { reason: String },
}

impl Default for Claim {
    fn default() -> Self {
        Self::Unknown {
            reason: "not given".to_owned(),
        }
    }
}

impl Claim {
    /// The text, or `None` for an unknown.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Observed { text, .. } | Self::Inferred { text, .. } | Self::Assumed { text } => {
                Some(text)
            }
            Self::Unknown { .. } => None,
        }
    }

    #[must_use]
    pub fn citations(&self) -> &[Citation] {
        match self {
            Self::Observed { citations, .. } | Self::Inferred { citations, .. } => citations,
            Self::Assumed { .. } | Self::Unknown { .. } => &[],
        }
    }

    /// Whether the claim says something, and says it honestly. An assumption that is marked
    /// as one passes. A claim marked observed or inferred needs citations that still hold.
    ///
    /// # Errors
    /// When the claim is unknown, or its grade is not backed.
    pub fn given(&self, context: Context<'_>) -> Result<(), Unusable> {
        match self.supports(context) {
            Err(Unusable::Assumed) => Ok(()),
            result => result,
        }
    }

    /// Whether other claims may rest on this one.
    ///
    /// # Errors
    /// When the claim is unknown or assumed, or a citation does not hold.
    pub fn supports(&self, context: Context<'_>) -> Result<(), Unusable> {
        match self {
            Self::Unknown { reason } => return Err(Unusable::Unknown(reason.clone())),
            Self::Observed { text, .. } | Self::Inferred { text, .. } | Self::Assumed { text }
                if text.trim().is_empty() =>
            {
                return Err(Unusable::Unknown("the text is empty".to_owned()));
            }
            Self::Assumed { .. } => return Err(Unusable::Assumed),
            _ if self.citations().is_empty() => return Err(Unusable::NoCitation),
            _ => {}
        }
        self.citations().iter().try_for_each(|c| c.check(context))
    }
}
