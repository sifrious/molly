//! The list of every actor of a project, and what the list shows to be missing.
//!
//! An entry is a role, or a variant of a role. A variant is a state that changes what the
//! actor can do or see, such as a member whose subscription has expired. A variant enters
//! the list only with a citation of the code, rule or story that makes the difference.

use crate::claim::{Citation, Context, Unusable};
use crate::digest::is_commit;
use crate::gaps::Gaps;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// What sort of actor an entry describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    User,
    Agent,
    Worker,
    Developer,
}

/// One role, or one variant of a role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActorEntry {
    /// A stable name, such as `member.subscription-expired`.
    pub id: String,
    pub kind: EntryKind,
    pub role: String,
    /// The states that make this a variant. Empty for the role itself.
    #[serde(default)]
    pub variant: BTreeMap<String, String>,
    #[serde(default)]
    pub evidence: Vec<Citation>,
    /// The command that creates the actor, so that a problem can be reproduced.
    #[serde(default)]
    pub create_with: Option<String>,
    /// The routes, jobs and tools that the actor can use, by name.
    #[serde(default)]
    pub can: Vec<String>,
    /// The routes, jobs and tools that refuse the actor, by name.
    #[serde(default)]
    pub cannot: Vec<String>,
    /// The ids of the user stories about the actor.
    #[serde(default)]
    pub stories: Vec<String>,
    /// The commit at which the entry was last checked.
    pub checked_at: String,
}

impl ActorEntry {
    /// Refuses a variant when none of its citations holds. A citation that went stale beside
    /// one that holds is left to [`ActorList::findings`].
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        gaps.text(format!("{field}.id"), &self.id);
        gaps.text(format!("{field}.role"), &self.role);
        for (state, value) in &self.variant {
            let named = !state.trim().is_empty() && !value.trim().is_empty();
            let why = "a state needs a name and a value";
            gaps.need(named, format!("{field}.variant"), why);
        }
        let commit = is_commit(&self.checked_at);
        gaps.need(
            commit,
            format!("{field}.checked_at"),
            "not a full commit id",
        );
        self.check_evidence(field, gaps);
        for name in self.can.iter().filter(|name| self.cannot.contains(name)) {
            let why = format!("{name} is also listed under can");
            gaps.need(false, format!("{field}.cannot"), why);
        }
    }

    fn check_evidence(&self, field: &str, gaps: &mut Gaps<'_>) {
        for (i, citation) in self.evidence.iter().enumerate() {
            if let Err(why @ Unusable::Malformed(_)) = citation.check(gaps.context) {
                gaps.need(false, format!("{field}.evidence[{i}]"), why.to_string());
            }
        }
        let context = gaps.context;
        let cited = self.evidence.iter().any(|c| c.check(context).is_ok());
        let why = "a variant needs a citation that holds";
        let backed = self.variant.is_empty() || cited;
        gaps.need(backed, format!("{field}.evidence"), why);
    }

    /// Whether the entry cites a file that is not one of the documentation files.
    fn cites_code(&self, documentation: &BTreeSet<&str>) -> bool {
        let mut paths = self.evidence.iter().filter_map(Citation::path);
        paths.any(|path| !documentation.contains(path))
    }

    fn findings(&self, context: Context<'_>, found: &mut Vec<ActorFinding>) {
        let actor = || self.id.clone();
        let command = self.create_with.as_deref().unwrap_or_default();
        if command.trim().is_empty() {
            found.push(ActorFinding::NotCreatable { actor: actor() });
        }
        if self.stories.is_empty() {
            found.push(ActorFinding::NoStory { actor: actor() });
        }
        let mut stale = |why: &Unusable| {
            let why = why.to_string();
            found.push(ActorFinding::Recheck {
                actor: actor(),
                why,
            });
        };
        if self.evidence.is_empty() {
            stale(&Unusable::NoCitation);
        }
        for citation in &self.evidence {
            if let Err(why) = citation.check(context) {
                stale(&why);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntrypointKind {
    Route,
    Job,
    Tool,
}

/// A place where an actor reaches the project.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entrypoint {
    pub kind: EntrypointKind,
    /// The name as entries write it under `can`.
    pub name: String,
}

/// An actor that the documentation, an issue or a story names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mention {
    /// The role or the id of the actor.
    pub actor: String,
    /// The documentation file, from the top of the repository.
    pub path: String,
}

/// What the caller read from the project, for the list to be compared with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectFacts {
    pub entrypoints: Vec<Entrypoint>,
    pub mentions: Vec<Mention>,
}

/// Something that the list shows to be missing or out of date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "finding", rename_all = "snake_case", deny_unknown_fields)]
pub enum ActorFinding {
    /// No command creates the actor, so a problem of theirs cannot be reproduced yet.
    NotCreatable { actor: String },
    /// Nobody has said what the actor should be able to do.
    NoStory { actor: String },
    /// The evidence is missing or no longer holds.
    Recheck { actor: String, why: String },
    /// No entry lists the entrypoint under `can`.
    NoActor { entrypoint: Entrypoint },
    /// Documentation names the actor and no entry cites code for it. Saying that the actor
    /// does not exist still needs an absence record.
    NoCode { actor: String },
}

/// Why an entry was not added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DuplicateActor {
    Id(String),
    /// The entry with this id already has the role and the variant.
    Variant(String),
}

impl fmt::Display for DuplicateActor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Id(id) => write!(f, "the list already has an actor {id}"),
            Self::Variant(id) => write!(f, "{id} already has this role and variant"),
        }
    }
}

impl std::error::Error for DuplicateActor {}

/// Every actor of one project, in the order of their ids.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<ActorEntry>", into = "Vec<ActorEntry>")]
pub struct ActorList(BTreeMap<String, ActorEntry>);

impl ActorList {
    /// Adds an entry. [`ActorList::check`] tells whether its evidence holds.
    ///
    /// # Errors
    /// When the list already has the id, or the same role with the same variant.
    pub fn add(&mut self, entry: ActorEntry) -> Result<(), DuplicateActor> {
        if self.0.contains_key(&entry.id) {
            return Err(DuplicateActor::Id(entry.id));
        }
        let same = |old: &&ActorEntry| old.role == entry.role && old.variant == entry.variant;
        if let Some(old) = self.iter().find(same) {
            return Err(DuplicateActor::Variant(old.id.clone()));
        }
        self.0.insert(entry.id.clone(), entry);
        Ok(())
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&ActorEntry> {
        self.0.get(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &ActorEntry> {
        self.0.values()
    }

    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        for (id, entry) in &self.0 {
            entry.check(&format!("{field}[{id}]"), gaps);
        }
    }

    /// What is missing or out of date: first by entry, then the entrypoints without an actor,
    /// then the documented actors without code.
    #[must_use]
    pub fn findings(&self, context: Context<'_>, facts: &ProjectFacts) -> Vec<ActorFinding> {
        let mut found = Vec::new();
        for entry in self.iter() {
            entry.findings(context, &mut found);
        }
        let used: BTreeSet<&String> = self.iter().flat_map(|entry| &entry.can).collect();
        let entrypoints: BTreeSet<&Entrypoint> = facts.entrypoints.iter().collect();
        for entrypoint in entrypoints {
            if !used.contains(&entrypoint.name) {
                let entrypoint = entrypoint.clone();
                found.push(ActorFinding::NoActor { entrypoint });
            }
        }
        for actor in self.without_code(&facts.mentions) {
            let actor = actor.to_owned();
            found.push(ActorFinding::NoCode { actor });
        }
        found
    }

    fn without_code<'a>(&self, mentions: &'a [Mention]) -> BTreeSet<&'a str> {
        let documentation = mentions
            .iter()
            .map(|mention| mention.path.as_str())
            .collect();
        let in_code = |name: &str| {
            let mut entries = self.iter();
            entries.any(|e| (e.role == name || e.id == name) && e.cites_code(&documentation))
        };
        let names = mentions.iter().map(|mention| mention.actor.as_str());
        names.filter(|name| !in_code(name)).collect()
    }
}

impl TryFrom<Vec<ActorEntry>> for ActorList {
    type Error = DuplicateActor;

    fn try_from(entries: Vec<ActorEntry>) -> Result<Self, DuplicateActor> {
        let mut list = Self::default();
        entries.into_iter().try_for_each(|entry| list.add(entry))?;
        Ok(list)
    }
}

impl From<ActorList> for Vec<ActorEntry> {
    fn from(list: ActorList) -> Self {
        list.0.into_values().collect()
    }
}
