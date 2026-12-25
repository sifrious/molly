//! What each application index changed, file by file.
//!
//! A publication replaces the graph of its scope, so the store writes the difference in the same
//! transaction: one `index_history` row, and one `source_history` row for each file that was
//! added, changed or removed, with the SHA-256 of its text before and after.

use std::collections::BTreeMap;

use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::namespaces::{GraphNamespace, SourceManifest};
use crate::store::{KnowledgeStore, StoreError};

/// The files of one revision that a new index is compared with: their paths and the SHA-256 of
/// their text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionFiles {
    pub revision: String,
    pub files: BTreeMap<String, String>,
}

/// How a file differs between two indexes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileChange {
    Added,
    Changed,
    Removed,
}

impl FileChange {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Changed => "changed",
            Self::Removed => "removed",
        }
    }

    fn parse(text: &str) -> Result<Self, StoreError> {
        match text {
            "added" => Ok(Self::Added),
            "changed" => Ok(Self::Changed),
            "removed" => Ok(Self::Removed),
            other => Err(StoreError::from(format!(
                "KNOWLEDGE_HISTORY_INVALID: Unknown file change '{other}'."
            ))),
        }
    }
}

/// One file that an index added, changed or removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHistory {
    pub path: String,
    pub change: FileChange,
    pub before_sha256: Option<String>,
    pub after_sha256: Option<String>,
}

/// One publication of an application index, and how many files it changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexChange {
    #[serde(skip)]
    pub id: i64,
    /// The revision the files are compared with. `None` when nothing was indexed before.
    pub from_revision: Option<String>,
    /// `commit`, `working_tree`, or `None` when the earlier index did not say.
    pub from_source: Option<String>,
    pub to_revision: String,
    pub to_source: Option<String>,
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    pub indexer_version: Option<String>,
    pub observed_at: String,
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
}

fn metadata_text(manifest: &SourceManifest, key: &str) -> Option<String> {
    manifest.metadata[key].as_str().map(str::to_owned)
}

/// The differences between two sets of files, in the order of their paths.
fn differences(
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
) -> Vec<FileHistory> {
    let mut out = BTreeMap::new();
    for (path, sha) in after {
        let change = match before.get(path) {
            None => FileChange::Added,
            Some(old) if old == sha => continue,
            Some(_) => FileChange::Changed,
        };
        out.insert(path, (change, before.get(path), Some(sha)));
    }
    for (path, sha) in before {
        if !after.contains_key(path) {
            out.insert(path, (FileChange::Removed, Some(sha), None));
        }
    }
    out.into_iter()
        .map(|(path, (change, before, after))| FileHistory {
            path: path.clone(),
            change,
            before_sha256: before.cloned(),
            after_sha256: after.cloned(),
        })
        .collect()
}

fn stored_files(
    conn: &rusqlite::Connection,
    namespace: &str,
    version: &str,
) -> Result<BTreeMap<String, String>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT source_key, COALESCE(digest, '') FROM sources
         WHERE namespace = ?1 AND version = ?2 AND type = 'app_file'",
    )?;
    let rows = stmt.query_map([namespace, version], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// What the store holds for a scope before a publication replaces it.
pub(crate) struct Before {
    revision: Option<String>,
    source: Option<String>,
    files: BTreeMap<String, String>,
}

impl Before {
    /// Read it in the transaction that is about to replace it. With `previous`, the caller named
    /// the revision to compare with.
    pub(crate) fn read(
        tx: &Transaction<'_>,
        graph_namespace: &str,
        manifest: &SourceManifest,
        previous: Option<&RevisionFiles>,
    ) -> Result<Self, StoreError> {
        if let Some(previous) = previous {
            return Ok(Self {
                revision: Some(previous.revision.clone()),
                source: Some("commit".to_owned()),
                files: previous.files.clone(),
            });
        }
        let row: Option<(String, String)> = tx
            .query_row(
                "SELECT revision, metadata FROM source_manifests
                 WHERE workspace_id = ?1 AND namespace = ?2 AND scope_version = ?3",
                [
                    manifest.workspace_id.as_str(),
                    manifest.namespace.as_str(),
                    manifest.scope_version.as_str(),
                ],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let source = row.as_ref().and_then(|(_, metadata)| {
            let metadata: Value = serde_json::from_str(metadata).ok()?;
            metadata["source"].as_str().map(str::to_owned)
        });
        Ok(Self {
            revision: row.map(|(revision, _)| revision),
            source,
            files: stored_files(tx, graph_namespace, &manifest.scope_version)?,
        })
    }

    /// Record the difference with the files that `manifest` published in this transaction.
    pub(crate) fn record(
        self,
        tx: &Transaction<'_>,
        graph_namespace: &str,
        manifest: &SourceManifest,
    ) -> Result<IndexChange, StoreError> {
        let after = stored_files(tx, graph_namespace, &manifest.scope_version)?;
        let files = differences(&self.files, &after);
        let count = |change| files.iter().filter(|f| f.change == change).count();
        let mut change = IndexChange {
            id: 0,
            from_revision: self.revision,
            from_source: self.source,
            to_revision: manifest.revision.clone(),
            to_source: metadata_text(manifest, "source"),
            reference: metadata_text(manifest, "ref"),
            indexer_version: metadata_text(manifest, "indexer_version"),
            observed_at: manifest.observed_at.clone(),
            added: count(FileChange::Added),
            changed: count(FileChange::Changed),
            removed: count(FileChange::Removed),
        };
        tx.execute(
            "INSERT INTO index_history (
                workspace_id, namespace, scope_version, from_revision, from_source, to_revision,
                to_source, ref, indexer_version, observed_at, added, changed, removed,
                manifest_sha256
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                manifest.workspace_id,
                manifest.namespace.as_str(),
                manifest.scope_version,
                change.from_revision,
                change.from_source,
                change.to_revision,
                change.to_source,
                change.reference,
                change.indexer_version,
                change.observed_at,
                change.added as i64,
                change.changed as i64,
                change.removed as i64,
                manifest.manifest_sha256,
            ],
        )?;
        change.id = tx.last_insert_rowid();
        let mut stmt = tx.prepare(
            "INSERT INTO source_history (history_id, path, change, before_sha256, after_sha256)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for file in &files {
            stmt.execute(params![
                change.id,
                file.path,
                file.change.as_str(),
                file.before_sha256,
                file.after_sha256,
            ])?;
        }
        Ok(change)
    }
}

impl KnowledgeStore {
    /// The newest `limit` index changes of a scope, newest first. A store that no version of
    /// Molly with a history has written yet gives none.
    pub fn index_changes(
        &self,
        workspace_id: &str,
        namespace: GraphNamespace,
        scope_version: &str,
        limit: usize,
    ) -> Result<Vec<IndexChange>, StoreError> {
        if !self.has_tables(&["index_history"])? {
            return Ok(Vec::new());
        }
        let mut stmt = self.connection().prepare(
            "SELECT id, from_revision, from_source, to_revision, to_source, ref, indexer_version,
                    observed_at, added, changed, removed
             FROM index_history
             WHERE workspace_id = ?1 AND namespace = ?2 AND scope_version = ?3
             ORDER BY id DESC LIMIT ?4",
        )?;
        let count = |n: i64| usize::try_from(n).unwrap_or(0);
        let rows = stmt.query_map(
            params![
                workspace_id,
                namespace.as_str(),
                scope_version,
                i64::try_from(limit).unwrap_or(i64::MAX)
            ],
            |r| {
                Ok(IndexChange {
                    id: r.get(0)?,
                    from_revision: r.get(1)?,
                    from_source: r.get(2)?,
                    to_revision: r.get(3)?,
                    to_source: r.get(4)?,
                    reference: r.get(5)?,
                    indexer_version: r.get(6)?,
                    observed_at: r.get(7)?,
                    added: count(r.get(8)?),
                    changed: count(r.get(9)?),
                    removed: count(r.get(10)?),
                })
            },
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The first `limit` files of one index change, in the order of their paths.
    pub fn changed_files(
        &self,
        change: &IndexChange,
        limit: usize,
    ) -> Result<Vec<FileHistory>, StoreError> {
        let mut stmt = self.connection().prepare(
            "SELECT path, change, before_sha256, after_sha256 FROM source_history
             WHERE history_id = ?1 ORDER BY path LIMIT ?2",
        )?;
        let rows = stmt.query_map(
            params![change.id, i64::try_from(limit).unwrap_or(i64::MAX)],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get(2)?,
                    r.get(3)?,
                ))
            },
        )?;
        let mut out = Vec::new();
        for row in rows {
            let (path, change, before_sha256, after_sha256) = row?;
            out.push(FileHistory {
                path,
                change: FileChange::parse(&change)?,
                before_sha256,
                after_sha256,
            });
        }
        Ok(out)
    }

    /// The paths and digests of the files in the graph of a scope.
    pub fn indexed_files(
        &self,
        graph_namespace: &str,
        version: &str,
    ) -> Result<BTreeMap<String, String>, StoreError> {
        stored_files(self.connection(), graph_namespace, version)
    }
}
