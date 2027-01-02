//! The record of one incoming change.
//!
//! The signal is kept word for word, and nothing changes a record after it is made. Later
//! steps compare against the signal, not against a summary of it.

use crate::digest;
use molly_verify::sha256_hex;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// The `schema_version` of a change record.
pub const SCHEMA_VERSION: &str = "loop-change.v1";

/// Where a signal came from.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    MergeRequest,
    Telegram,
    Sentry,
    Mixpanel,
    Prompt,
    /// Another person's pull or merge request, read to review it. Such a run proposes and
    /// never changes their branch.
    Review,
    /// Work that an earlier run left.
    FollowUp,
    Other,
}

/// Who recorded the change, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    /// The program or command that made the record.
    pub recorded_by: String,
    /// When it was recorded, in RFC 3339.
    pub recorded_at: String,
    /// The id of the command that carried the change, when there was one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_id: Option<String>,
    /// Where to open the original.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locator: Option<String>,
}

/// The run that a follow-up came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Parent {
    /// The id of the parent's change record.
    pub change: String,
    /// How many runs came before this one. The first follow-up has depth 1.
    pub depth: u32,
}

/// What a caller knows when a change arrives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arrival {
    pub source: Source,
    /// The id that the source gives the item, such as an issue or message id.
    pub source_id: String,
    /// When it happened at the source, in RFC 3339.
    pub occurred_at: String,
    /// The original text, unchanged.
    pub signal: String,
    pub provenance: Provenance,
    /// Only a follow-up has a parent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Parent>,
}

/// One incoming change. Read its fields through the methods: a record never changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "Stored", into = "Stored")]
pub struct ChangeRecord {
    id: String,
    sha256: String,
    arrival: Arrival,
}

/// The JSON of a change record.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Stored {
    #[schemars(extend("const" = "loop-change.v1"))]
    schema_version: String,
    id: String,
    source: Source,
    source_id: String,
    occurred_at: String,
    signal: String,
    signal_sha256: String,
    provenance: Provenance,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<Parent>,
}

/// Why a change record was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeError {
    /// This field is empty.
    Empty(&'static str),
    /// The record names a schema version that this crate does not read.
    SchemaVersion(String),
    /// A follow-up names no parent, or another source names one.
    Parent,
    /// The stored digest is not the digest of the signal.
    SignalDigest,
    /// The stored id does not follow from the source, the source id and the digest.
    Id,
}

impl fmt::Display for ChangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty(field) => write!(f, "{field} is empty"),
            Self::SchemaVersion(found) => {
                write!(f, "schema_version is {found}, expected {SCHEMA_VERSION}")
            }
            Self::Parent => write!(f, "a follow-up, and only a follow-up, names its parent"),
            Self::SignalDigest => write!(f, "signal_sha256 is not the digest of the signal"),
            Self::Id => write!(
                f,
                "id does not match the source, source_id and signal_sha256"
            ),
        }
    }
}

impl std::error::Error for ChangeError {}

impl ChangeRecord {
    /// Records an arrival. Two arrivals with the same source, source id and signal get the
    /// same id.
    ///
    /// # Errors
    /// When a required field is empty.
    pub fn new(arrival: Arrival) -> Result<Self, ChangeError> {
        for (field, text) in [
            ("source_id", &arrival.source_id),
            ("occurred_at", &arrival.occurred_at),
            ("signal", &arrival.signal),
            ("provenance.recorded_by", &arrival.provenance.recorded_by),
            ("provenance.recorded_at", &arrival.provenance.recorded_at),
        ] {
            if text.trim().is_empty() {
                return Err(ChangeError::Empty(field));
            }
        }
        if (arrival.source == Source::FollowUp) != arrival.parent.is_some() {
            return Err(ChangeError::Parent);
        }
        let sha256 = sha256_hex(arrival.signal.as_bytes());
        let id = digest::of(&(arrival.source, &arrival.source_id, &sha256));
        Ok(Self {
            id,
            sha256,
            arrival,
        })
    }

    /// The id, which follows from the source, the source id and the signal.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The SHA-256 of the signal.
    #[must_use]
    pub fn signal_sha256(&self) -> &str {
        &self.sha256
    }

    /// The original text.
    #[must_use]
    pub fn signal(&self) -> &str {
        &self.arrival.signal
    }

    #[must_use]
    pub fn arrival(&self) -> &Arrival {
        &self.arrival
    }
}

impl TryFrom<Stored> for ChangeRecord {
    type Error = ChangeError;

    fn try_from(stored: Stored) -> Result<Self, ChangeError> {
        if stored.schema_version != SCHEMA_VERSION {
            return Err(ChangeError::SchemaVersion(stored.schema_version));
        }
        let record = Self::new(Arrival {
            source: stored.source,
            source_id: stored.source_id,
            occurred_at: stored.occurred_at,
            signal: stored.signal,
            provenance: stored.provenance,
            parent: stored.parent,
        })?;
        if record.sha256 != stored.signal_sha256 {
            return Err(ChangeError::SignalDigest);
        }
        if record.id != stored.id {
            return Err(ChangeError::Id);
        }
        Ok(record)
    }
}

impl From<ChangeRecord> for Stored {
    fn from(record: ChangeRecord) -> Self {
        let arrival = record.arrival;
        Self {
            schema_version: SCHEMA_VERSION.to_owned(),
            id: record.id,
            source: arrival.source,
            source_id: arrival.source_id,
            occurred_at: arrival.occurred_at,
            signal: arrival.signal,
            signal_sha256: record.sha256,
            provenance: arrival.provenance,
            parent: arrival.parent,
        }
    }
}

/// The changes seen so far. The first record of a change stays; a repeat adds nothing.
#[derive(Debug, Default)]
pub struct Changes(BTreeMap<String, ChangeRecord>);

impl Changes {
    /// Keeps the record. Returns `false` when the change was already here.
    pub fn add(&mut self, record: ChangeRecord) -> bool {
        if self.0.contains_key(record.id()) {
            return false;
        }
        self.0.insert(record.id().to_owned(), record);
        true
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&ChangeRecord> {
        self.0.get(id)
    }

    /// Every record, in the order of their ids.
    pub fn iter(&self) -> impl Iterator<Item = &ChangeRecord> {
        self.0.values()
    }
}
