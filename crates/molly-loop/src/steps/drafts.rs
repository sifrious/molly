use super::Earlier;
use crate::actor::Approval;
use crate::change::Source;
use crate::digest::is_sha256;
use crate::gaps::Gaps;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DraftKind {
    Documentation,
    /// A message or a comment to somebody.
    Communication,
    Ticket,
    /// A branch to push.
    Push,
    MergeRequest,
}

/// Where a draft is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Location {
    Repository {
        repository: String,
        path: String,
    },
    /// A folder that is kept, such as a notes folder, as an absolute or `~/` path.
    Folder {
        path: String,
    },
    Url {
        url: String,
    },
    /// A row that an application keeps in its database, for a text that has no address yet,
    /// such as the description of a merge request that nobody opened.
    Record {
        application: String,
        id: String,
    },
}

/// Folders that a machine or a session clears.
const TEMPORARY: [&str; 9] = [
    "tmp",
    "temp",
    ".tmp",
    "scratch",
    "scratchpad",
    ".claude",
    "claude-tool-results",
    "shm",
    "user-data",
];

impl Location {
    /// Whether the draft is still there after the session and the machine are gone.
    #[must_use]
    pub fn is_permanent(&self) -> bool {
        let kept = |path: &str| {
            let mut segments = path.split('/');
            let cleared = |s: &str| TEMPORARY.iter().any(|t| t.eq_ignore_ascii_case(s));
            let machine = path.contains("/var/folders/") || path.starts_with("/run/");
            let named = path.contains(char::is_alphanumeric);
            named && !machine && !segments.any(|s| s == ".." || cleared(s))
        };
        match self {
            Self::Repository { repository, path } => {
                !repository.trim().is_empty() && crate::claim::is_repo_path(path) && kept(path)
            }
            Self::Folder { path } => {
                (path.starts_with('/') || path.starts_with("~/")) && kept(path)
            }
            Self::Url { url } => url.strip_prefix("https://").is_some_and(|rest| {
                let host = rest.split(['/', ':', '?', '#']).next().unwrap_or_default();
                let spaced = host.contains(char::is_whitespace);
                host.contains('.') && !spaced && !host.starts_with("127.")
            }),
            Self::Record { application, id } => {
                !application.trim().is_empty() && !id.trim().is_empty()
            }
        }
    }
}

/// One piece of documentation or communication, written and not yet published.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Draft {
    pub id: String,
    pub kind: Option<DraftKind>,
    pub title: String,
    /// What the reader needs it for.
    pub purpose: String,
    pub location: Option<Location>,
    /// The digest of the draft's text.
    pub sha256: String,
    /// Whether other people see a published documentation page. The other kinds always reach
    /// other people.
    pub seen_by_others: bool,
}

impl Draft {
    /// Whether publishing the draft reaches somebody else, so that a person approves it first.
    #[must_use]
    pub fn reaches_others(&self) -> bool {
        self.seen_by_others || self.kind != Some(DraftKind::Documentation)
    }
}

/// Everything that should be written about the change, as drafts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Drafts {
    pub items: Vec<Draft>,
}

impl Drafts {
    pub(super) fn check(&self, gaps: &mut Gaps<'_>) {
        gaps.some("items", &self.items);
        let review = gaps.context.change.arrival().source == Source::Review;
        for (i, draft) in self.items.iter().enumerate() {
            let field = format!("items[{i}]");
            gaps.text(format!("{field}.id"), &draft.id);
            let first = self.items[..i].iter().all(|other| other.id != draft.id);
            gaps.need(first, format!("{field}.id"), "used twice");
            gaps.need(draft.kind.is_some(), format!("{field}.kind"), "not given");
            gaps.text(format!("{field}.title"), &draft.title);
            gaps.text(format!("{field}.purpose"), &draft.purpose);
            let digest = is_sha256(&draft.sha256);
            gaps.need(digest, format!("{field}.sha256"), "not a digest");
            let kept = draft.location.as_ref().is_some_and(Location::is_permanent);
            let why = "has no permanent location";
            gaps.need(kept, format!("{field}.location"), why);
            let theirs = review && draft.kind == Some(DraftKind::Push);
            let why = "a review never pushes to the author's branch";
            gaps.need(!theirs, format!("{field}.kind"), why);
        }
    }
}

/// Proof that a draft was published, sent or pushed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    /// The link, message id or commit.
    pub reference: String,
    pub at: String,
    /// The digest of the text that went out. It must be the approved draft.
    pub sha256: String,
}

/// What became of one draft.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Published {
    pub draft: String,
    /// Covers the digest of the draft.
    pub approval: Option<Approval>,
    pub receipt: Option<Receipt>,
    /// The person who publishes it themselves, for a caller that cannot. The run then has no
    /// receipt, and does not say that the draft went out.
    pub handed_to: Option<Approval>,
    /// Why a person decided not to publish it.
    pub declined: Option<Approval>,
}

/// The receipts of everything that was published, sent or pushed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Publish {
    pub items: Vec<Published>,
}

impl Publish {
    /// The drafts that wait for a person before anybody publishes them.
    #[must_use]
    pub fn held<'a>(&self, drafts: &'a Drafts) -> Vec<&'a Draft> {
        let approved = |draft: &Draft| {
            let item = self.items.iter().find(|item| item.draft == draft.id);
            item.is_some_and(|item| {
                let said = [&item.approval, &item.handed_to, &item.declined];
                let said = said.into_iter().flatten();
                said.into_iter()
                    .any(|a| a.by.is_person() && a.covers == draft.sha256)
            })
        };
        let reaching = drafts.items.iter().filter(|d| d.reaches_others());
        reaching.filter(|draft| !approved(draft)).collect()
    }

    pub(super) fn check(&self, earlier: &Earlier<'_>, gaps: &mut Gaps<'_>) {
        let Some(drafts) = earlier.drafts() else {
            let empty = self.items.is_empty();
            gaps.need(empty, "items", "there are no drafts to publish");
            return;
        };
        for item in &self.items {
            let known = drafts.items.iter().any(|draft| draft.id == item.draft);
            gaps.need(known, format!("items[{}]", item.draft), "no such draft");
        }
        let held = self.held(drafts);
        for draft in &drafts.items {
            let field = format!("items[{}]", draft.id);
            if held.iter().any(|h| h.id == draft.id) {
                gaps.person(field, "other people will see it, and nobody approved it");
                continue;
            }
            let item = self.items.iter().find(|item| item.draft == draft.id);
            let receipt = item.and_then(|item| item.receipt.as_ref());
            if let Some(declined) = item.and_then(|item| item.declined.as_ref()) {
                let place = format!("{field}.declined");
                Approval::check(Some(declined), &draft.sha256, &place, gaps);
                let why = "a declined draft went out";
                gaps.need(receipt.is_none(), format!("{field}.receipt"), why);
                continue;
            }
            if let Some(handed_to) = item.and_then(|item| item.handed_to.as_ref()) {
                let place = format!("{field}.handed_to");
                Approval::check(Some(handed_to), &draft.sha256, &place, gaps);
                let why = "a draft that a person publishes has no receipt here";
                gaps.need(receipt.is_none(), format!("{field}.receipt"), why);
                continue;
            }
            let sent = receipt.is_some_and(|r| !r.reference.trim().is_empty());
            gaps.need(sent, format!("{field}.receipt"), "no receipt");
            let same = receipt.is_none_or(|r| r.sha256 == draft.sha256);
            let why = "what went out is not the draft";
            gaps.need(same, format!("{field}.receipt.sha256"), why);
        }
    }
}
