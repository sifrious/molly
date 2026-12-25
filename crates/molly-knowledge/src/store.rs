//! Native Rust SQLite store for `.molly/knowledge.sqlite` (MME-9513).
//!
//! Owns the schema, atomic snapshot publication, bounded graph traversal, and
//! independently versioned source manifests across `framework`, `application`, and `work`.
//! Remains round-trip compatible with PHP `GraphSchema` v1 readers.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params_from_iter};
use serde_json::{Map, Value};

use crate::graph_query::GraphQuery;
use crate::graph_result::GraphResult;
use crate::graph_schema::{
    ADDITIVE_TABLES, BUSY_TIMEOUT_MS, DDL, HISTORY_DDL, JOURNAL_MODE, MANIFEST_DDL, METADATA_KEY,
    VERSION,
};
use crate::graph_snapshot::GraphSnapshot;
use crate::index_history::{Before, IndexChange, RevisionFiles};
use crate::namespaces::{GraphNamespace, SourceManifest, SourceStatus, VersionCompatibility};
use crate::record_ids::{edge_id, node_id, source_id};

/// Counts returned after replacing or querying a `(namespace, version)` snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotCounts {
    pub sources: usize,
    pub nodes: usize,
    pub edges: usize,
}

/// Bounded workspace overview, mirroring `Graph::overview`.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphOverview {
    pub nodes: Vec<Value>,
    pub edges: Vec<Value>,
    pub truncated: bool,
}

/// Errors produced by `KnowledgeStore`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError {
    pub message: String,
}

impl StoreError {
    fn new(msg: impl Into<String>) -> Self {
        Self {
            message: msg.into(),
        }
    }
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(err: rusqlite::Error) -> Self {
        Self::new(format!("KNOWLEDGE_STORE_SQLITE: {err}"))
    }
}

impl From<String> for StoreError {
    fn from(message: String) -> Self {
        Self { message }
    }
}

/// Native Rust owner of `.molly/knowledge.sqlite`.
pub struct KnowledgeStore {
    conn: Connection,
    path: Option<PathBuf>,
    /// Nesting depth of `with_consistent_read`; the outermost call owns the SQLite transaction.
    read_depth: Cell<u32>,
}

/// Ends the outermost consistent-read transaction, also when the closure panics.
struct ReadGuard<'a> {
    store: &'a KnowledgeStore,
    owns_transaction: bool,
}

impl Drop for ReadGuard<'_> {
    fn drop(&mut self) {
        let depth = self.store.read_depth.get();
        self.store.read_depth.set(depth.saturating_sub(1));
        if self.owns_transaction {
            let _ = self.store.conn.execute_batch("ROLLBACK");
        }
    }
}

fn sidecar_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// True when a WAL, shared-memory or rollback-journal file exists beside `path`.
fn has_live_sidecars(path: &Path) -> bool {
    ["-wal", "-shm", "-journal"]
        .iter()
        .any(|suffix| fs::symlink_metadata(sidecar_path(path, suffix)).is_ok())
}

/// Size and modification time of the main database file.
fn source_fingerprint(path: &Path) -> Option<(u64, Option<std::time::SystemTime>)> {
    fs::metadata(path)
        .ok()
        .map(|m| (m.len(), m.modified().ok()))
}

/// How often a read of a store that nobody has open starts again when it changes meanwhile.
const READ_ONLY_ATTEMPTS: usize = 5;

/// Opens a store that only gets read. With `quiescent`, no connection has it open, and SQLite
/// reads the one file and makes none beside it.
fn open_read_only(path: &Path, quiescent: bool) -> Result<Connection, StoreError> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = if quiescent {
        let uri = format!("file:{}?immutable=1", uri_encode_path(path));
        Connection::open_with_flags(uri, flags | OpenFlags::SQLITE_OPEN_URI)?
    } else {
        Connection::open_with_flags(path, flags)?
    };
    conn.busy_timeout(std::time::Duration::from_millis(BUSY_TIMEOUT_MS))?;
    Ok(conn)
}

/// Percent-encodes a path for a SQLite `file:` URI, keeping `/` and unreserved characters.
fn uri_encode_path(path: &Path) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for byte in path.to_string_lossy().bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn reject_symlinks(path: &Path) -> Result<(), StoreError> {
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(StoreError::new(format!(
            "KNOWLEDGE_DATABASE_INVALID: Refusing symlinked path '{}'.",
            path.display()
        )));
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && let Ok(meta) = fs::symlink_metadata(parent)
        && meta.file_type().is_symlink()
    {
        return Err(StoreError::new(format!(
            "KNOWLEDGE_DATABASE_INVALID: Refusing symlinked directory '{}'.",
            parent.display()
        )));
    }
    let mut cur = PathBuf::new();
    for comp in path.components() {
        cur.push(comp);
        if comp.as_os_str() == ".molly"
            && let Ok(meta) = fs::symlink_metadata(&cur)
            && meta.file_type().is_symlink()
        {
            return Err(StoreError::new(format!(
                "KNOWLEDGE_DATABASE_INVALID: Refusing symlinked .molly directory '{}'.",
                cur.display()
            )));
        }
    }
    Ok(())
}

fn configure_connection(conn: &Connection, file_backed: bool) -> Result<(), StoreError> {
    conn.execute_batch(&format!(
        "PRAGMA busy_timeout = {BUSY_TIMEOUT_MS};\nPRAGMA foreign_keys = ON;"
    ))?;
    if file_backed {
        let mode: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case(JOURNAL_MODE) {
            let _: String =
                conn.query_row(&format!("PRAGMA journal_mode = {JOURNAL_MODE}"), [], |r| {
                    r.get(0)
                })?;
        }
    }
    Ok(())
}

impl KnowledgeStore {
    /// Opens an in-memory SQLite store and runs schema migration.
    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory()?;
        configure_connection(&conn, false)?;
        let mut store = Self {
            conn,
            path: None,
            read_depth: Cell::new(0),
        };
        store.migrate()?;
        store.assert_compatible()?;
        Ok(store)
    }

    /// Opens or creates a file-backed SQLite store, refusing symlinked database paths.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref();
        if path.as_os_str().is_empty() {
            return Err(StoreError::new(
                "KNOWLEDGE_DATABASE_INVALID: Configure a database path.",
            ));
        }
        reject_symlinks(path)?;
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| {
                StoreError::new(format!(
                    "DATABASE_UNWRITABLE: Could not create directory '{}': {e}",
                    parent.display()
                ))
            })?;
            reject_symlinks(parent)?;
        }
        let conn = Connection::open(path).map_err(|e| {
            StoreError::new(format!(
                "DATABASE_UNWRITABLE: Molly could not open the knowledge database '{}': {e}",
                path.display()
            ))
        })?;
        configure_connection(&conn, true)?;
        let mut store = Self {
            conn,
            path: Some(path.to_path_buf()),
            read_depth: Cell::new(0),
        };
        store.migrate()?;
        store.assert_compatible()?;
        Ok(store)
    }

    /// Opens an existing file-backed SQLite store WITHOUT auto-migrating, so callers and tests
    /// can verify `assert_compatible` against missing, stale, or unsupported schema versions.
    pub fn open_existing_raw(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref();
        reject_symlinks(path)?;
        let conn = Connection::open(path)?;
        configure_connection(&conn, true)?;
        Ok(Self {
            conn,
            path: Some(path.to_path_buf()),
            read_depth: Cell::new(0),
        })
    }

    /// Runs `f` inside one deferred read transaction so every read it performs sees the same
    /// pinned SQLite snapshot generation, even while another connection publishes.
    ///
    /// Calls nest: only the outermost call opens and closes the transaction, so
    /// `compile_evidence`, `retrieve_framework_docs` and `retrieve_work_evidence` can each use
    /// it without "cannot start a transaction within a transaction" errors. The transaction is
    /// rolled back on exit (also on error or panic); it never writes.
    pub fn with_consistent_read<T, E>(
        &self,
        f: impl FnOnce(&KnowledgeStore) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<StoreError>,
    {
        let depth = self.read_depth.get();
        let owns_transaction = depth == 0 && self.conn.is_autocommit();
        if owns_transaction {
            self.conn
                .execute_batch("BEGIN DEFERRED")
                .map_err(StoreError::from)?;
            // The first read statement is what pins the snapshot generation.
            let pinned: Result<i64, rusqlite::Error> = self.conn.query_row(
                "SELECT COUNT(*) FROM (SELECT 1 FROM sqlite_master LIMIT 1)",
                [],
                |r| r.get(0),
            );
            if let Err(err) = pinned {
                let _ = self.conn.execute_batch("ROLLBACK");
                return Err(StoreError::from(err).into());
            }
        }
        self.read_depth.set(depth + 1);
        let _guard = ReadGuard {
            store: self,
            owns_transaction,
        };
        f(self)
    }

    /// Writes a transactionally consistent copy of the SQLite store at `src` to `dest`.
    ///
    /// The source is opened read-only and copied with `VACUUM INTO`, which reads one pinned
    /// snapshot (including committed WAL content), so a concurrent publication can never yield
    /// a torn copy. `dest` must not exist. (`rusqlite`'s `backup` feature is not enabled in this
    /// workspace.)
    ///
    /// A read-only connection to a WAL database would create `-wal`/`-shm` files beside the
    /// source. When none of `-wal`, `-shm` or `-journal` exists, no connection has the
    /// database open, so the copy opens it `immutable=1` and writes nothing beside the source.
    /// If the source or its sidecars change while that copy runs, the copy is discarded and
    /// retried. When sidecars exist, the store is live: the copy opens it normally read-only and
    /// SQLite's own WAL locking provides the consistent snapshot.
    pub fn snapshot_file_consistent(src: &Path, dest: &Path) -> Result<(), StoreError> {
        reject_symlinks(src)?;
        if fs::symlink_metadata(dest).is_ok() {
            return Err(StoreError::new(format!(
                "KNOWLEDGE_SNAPSHOT_INVALID: Snapshot destination '{}' already exists.",
                dest.display()
            )));
        }
        let Some(dest_str) = dest.to_str() else {
            return Err(StoreError::new(
                "KNOWLEDGE_SNAPSHOT_INVALID: Snapshot destination is not valid UTF-8.",
            ));
        };

        for _ in 0..READ_ONLY_ATTEMPTS {
            let before = source_fingerprint(src);
            let quiescent = !has_live_sidecars(src);
            let conn = open_read_only(src, quiescent)?;
            let copied = conn.execute("VACUUM INTO ?1", [dest_str]);
            drop(conn);
            let stable =
                !quiescent || (before == source_fingerprint(src) && !has_live_sidecars(src));
            match copied {
                Ok(_) if stable => return Ok(()),
                Ok(_) => {
                    let _ = fs::remove_file(dest);
                }
                Err(err) if stable => {
                    let _ = fs::remove_file(dest);
                    return Err(err.into());
                }
                Err(_) => {
                    let _ = fs::remove_file(dest);
                }
            }
        }
        Err(StoreError::new(format!(
            "KNOWLEDGE_SNAPSHOT_UNSTABLE: '{}' kept changing while it was being copied.",
            src.display()
        )))
    }

    /// Runs `read` on the store at `path` without copying it and without writing to it or beside
    /// it. Every read of the closure sees the same generation of the store. When a writer opens a
    /// store that nobody had open, `read` runs again.
    ///
    /// Use this for a few rows. `snapshot_file_consistent` copies the whole store.
    pub fn read_only<T>(
        path: &Path,
        read: impl Fn(&KnowledgeStore) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        reject_symlinks(path)?;
        for _ in 0..READ_ONLY_ATTEMPTS {
            let before = source_fingerprint(path);
            let quiescent = !has_live_sidecars(path);
            let store = Self {
                conn: open_read_only(path, quiescent)?,
                path: Some(path.to_path_buf()),
                read_depth: Cell::new(0),
            };
            let result = store.with_consistent_read(|store| {
                store.assert_compatible()?;
                read(store)
            });
            drop(store);
            if !quiescent || (before == source_fingerprint(path) && !has_live_sidecars(path)) {
                return result;
            }
        }
        Err(StoreError::new(format!(
            "KNOWLEDGE_SNAPSHOT_UNSTABLE: '{}' kept changing while it was being read.",
            path.display()
        )))
    }

    pub(crate) fn connection(&self) -> &Connection {
        &self.conn
    }

    /// Whether the store has all of these tables.
    pub(crate) fn has_tables(&self, names: &[&str]) -> Result<bool, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        )?;
        for name in names {
            if !stmt.query_row([name], |r| r.get::<_, bool>(0))? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Path of the underlying SQLite file, if file-backed.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Returns the recorded integer `schema_version` from `schema_metadata`, if present.
    pub fn recorded_version(&self) -> Option<i64> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM schema_metadata WHERE key = ?1",
                [METADATA_KEY],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten();
        raw.and_then(|s| {
            if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
                s.parse::<i64>().ok()
            } else {
                None
            }
        })
    }

    /// Verifies recorded schema metadata is present and matches `VERSION`.
    pub fn assert_compatible(&self) -> Result<(), StoreError> {
        match self.recorded_version() {
            None => Err(StoreError::new(
                "KNOWLEDGE_SCHEMA_MISSING: Knowledge database has no schema_version metadata.",
            )),
            Some(v) if v > VERSION => Err(StoreError::new(format!(
                "KNOWLEDGE_SCHEMA_UNSUPPORTED: Knowledge database schema {v} is newer than Molly supports ({VERSION})."
            ))),
            Some(v) if v < VERSION => Err(StoreError::new(format!(
                "KNOWLEDGE_SCHEMA_STALE: Knowledge database schema {v} must be migrated to {VERSION} before use."
            ))),
            Some(_) => Ok(()),
        }
    }

    /// Applies schema DDL forward-only inside `BEGIN IMMEDIATE`; refuses newer schemas; idempotent.
    pub fn migrate(&mut self) -> Result<(), StoreError> {
        if let Some(current) = self.recorded_version() {
            if current > VERSION {
                return Err(StoreError::new(format!(
                    "KNOWLEDGE_SCHEMA_UNSUPPORTED: Knowledge database schema {current} is newer than Molly supports ({VERSION})."
                )));
            }
            if current == VERSION {
                // The additive tables are missing in a store that PHP or an older Molly made.
                if self.has_tables(&ADDITIVE_TABLES)? {
                    return Ok(());
                }
            }
        }

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(DDL)?;
        tx.execute_batch(MANIFEST_DDL)?;
        tx.execute_batch(HISTORY_DDL)?;
        tx.execute(
            "INSERT INTO schema_metadata (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [METADATA_KEY, &VERSION.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Atomically replaces one `(namespace, version)` snapshot inside `BEGIN IMMEDIATE`.
    pub fn replace_snapshot(
        &mut self,
        snapshot: &GraphSnapshot,
    ) -> Result<SnapshotCounts, StoreError> {
        // Re-validate snapshot before opening the write transaction.
        let validated = GraphSnapshot::new(
            snapshot.namespace.clone(),
            snapshot.version.clone(),
            snapshot.sources.clone(),
            snapshot.nodes.clone(),
            snapshot.edges.clone(),
        )?;

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        write_snapshot_in_tx(&tx, &validated)?;
        tx.commit()?;

        Ok(SnapshotCounts {
            sources: validated.sources.len(),
            nodes: validated.nodes.len(),
            edges: validated.edges.len(),
        })
    }

    /// Atomically publishes both a validated `GraphSnapshot` and its content-addressed
    /// `SourceManifest` in one `BEGIN IMMEDIATE` transaction. The manifest becomes the latest
    /// pointer for its `(workspace_id, namespace, scope_version)`; an earlier manifest for the
    /// same key is replaced. For the application graph, the same transaction records which files
    /// changed since that earlier manifest.
    pub fn publish_snapshot_with_manifest(
        &mut self,
        snapshot: &GraphSnapshot,
        manifest: &SourceManifest,
    ) -> Result<SnapshotCounts, StoreError> {
        self.publish(snapshot, manifest, None)
            .map(|(counts, _)| counts)
    }

    /// Publishes an application graph like `publish_snapshot_with_manifest`, and returns what
    /// changed. `previous` names the files to compare with. Without it, they are the ones that
    /// the store holds.
    pub fn publish_application(
        &mut self,
        snapshot: &GraphSnapshot,
        manifest: &SourceManifest,
        previous: Option<&RevisionFiles>,
    ) -> Result<IndexChange, StoreError> {
        let (_, change) = self.publish(snapshot, manifest, previous)?;
        change.ok_or_else(|| {
            StoreError::new("KNOWLEDGE_MANIFEST_INVALID: Manifest is not for an application graph.")
        })
    }

    fn publish(
        &mut self,
        snapshot: &GraphSnapshot,
        manifest: &SourceManifest,
        previous: Option<&RevisionFiles>,
    ) -> Result<(SnapshotCounts, Option<IndexChange>), StoreError> {
        let validated = GraphSnapshot::new(
            snapshot.namespace.clone(),
            snapshot.version.clone(),
            snapshot.sources.clone(),
            snapshot.nodes.clone(),
            snapshot.edges.clone(),
        )?;
        let expected_digest = validated.snapshot_digest();
        if manifest.snapshot_sha256 != expected_digest {
            return Err(StoreError::new(format!(
                "KNOWLEDGE_MANIFEST_INVALID: Manifest snapshot_sha256 '{}' does not match snapshot digest '{expected_digest}'.",
                manifest.snapshot_sha256
            )));
        }
        if !manifest.verify_digest() {
            return Err(StoreError::new(
                "KNOWLEDGE_MANIFEST_INVALID: Manifest manifest_sha256 does not match canonical payload.",
            ));
        }

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let before = match manifest.namespace {
            GraphNamespace::Application => {
                Some(Before::read(&tx, &validated.namespace, manifest, previous)?)
            }
            GraphNamespace::Framework | GraphNamespace::Work | GraphNamespace::Registered => None,
        };
        write_snapshot_in_tx(&tx, &validated)?;
        write_manifest_in_tx(&tx, manifest)?;
        let change = before
            .map(|before| before.record(&tx, &validated.namespace, manifest))
            .transpose()?;
        tx.commit()?;

        let counts = SnapshotCounts {
            sources: validated.sources.len(),
            nodes: validated.nodes.len(),
            edges: validated.edges.len(),
        };
        Ok((counts, change))
    }

    /// Atomically deletes all sources, nodes, and edges for a `(namespace, version)` scope,
    /// together with the `source_manifests` rows that point at that scope, in one
    /// `BEGIN IMMEDIATE` transaction.
    ///
    /// `namespace` is the workspace-scoped SQLite namespace (`framework:<ws>`,
    /// `application:<ws>`, `work:<ws>`), so only that workspace's manifest is removed. A legacy
    /// unscoped namespace (`framework`, `application`, `work`) removes that namespace's manifests
    /// for `version` in every workspace, matching the unscoped rows being deleted.
    pub fn delete_scope(
        &mut self,
        namespace: &str,
        version: &str,
    ) -> Result<SnapshotCounts, StoreError> {
        let before = self.counts(namespace, version)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        for table in ["edges", "nodes", "sources"] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE namespace = ?1 AND version = ?2"),
                [namespace, version],
            )?;
        }
        if let Some((graph_ns, workspace)) = split_scoped_namespace(namespace) {
            match workspace {
                Some(ws) => {
                    tx.execute(
                        "DELETE FROM source_manifests
                         WHERE workspace_id = ?1 AND namespace = ?2 AND scope_version = ?3",
                        [ws, graph_ns, version],
                    )?;
                }
                None => {
                    tx.execute(
                        "DELETE FROM source_manifests WHERE namespace = ?1 AND scope_version = ?2",
                        [graph_ns, version],
                    )?;
                }
            }
        }
        tx.commit()?;
        Ok(before)
    }

    /// Publishes or updates a `SourceManifest` row atomically.
    pub fn publish_manifest(&mut self, manifest: &SourceManifest) -> Result<(), StoreError> {
        if !manifest.verify_digest() {
            return Err(StoreError::new(
                "KNOWLEDGE_MANIFEST_INVALID: Manifest manifest_sha256 does not match canonical payload.",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        write_manifest_in_tx(&tx, manifest)?;
        tx.commit()?;
        Ok(())
    }

    /// Fetches a `SourceManifest` scoped strictly to `(workspace_id, namespace, scope_version)`.
    pub fn get_manifest(
        &self,
        workspace_id: &str,
        namespace: GraphNamespace,
        scope_version: &str,
    ) -> Result<Option<SourceManifest>, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT workspace_id, namespace, scope_version, revision, lock_hash, package_name,
                        package_version, docs_revision, compatibility, observed_at, watermark,
                        status, snapshot_sha256, manifest_sha256, metadata
                 FROM source_manifests
                 WHERE workspace_id = ?1 AND namespace = ?2 AND scope_version = ?3",
                [workspace_id, namespace.as_str(), scope_version],
                decode_manifest_row,
            )
            .optional()?;
        match row {
            Some(res) => Ok(Some(res?)),
            None => Ok(None),
        }
    }

    /// Lists all manifests belonging strictly to `workspace_id` in deterministic order.
    pub fn list_manifests(&self, workspace_id: &str) -> Result<Vec<SourceManifest>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT workspace_id, namespace, scope_version, revision, lock_hash, package_name,
                    package_version, docs_revision, compatibility, observed_at, watermark,
                    status, snapshot_sha256, manifest_sha256, metadata
             FROM source_manifests
             WHERE workspace_id = ?1
             ORDER BY namespace, scope_version",
        )?;
        let rows = stmt.query_map([workspace_id], decode_manifest_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row??);
        }
        Ok(out)
    }

    /// Removes a manifest entry for `(workspace_id, namespace, scope_version)`.
    pub fn invalidate_manifest(
        &mut self,
        workspace_id: &str,
        namespace: GraphNamespace,
        scope_version: &str,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "DELETE FROM source_manifests
             WHERE workspace_id = ?1 AND namespace = ?2 AND scope_version = ?3",
            [workspace_id, namespace.as_str(), scope_version],
        )?;
        Ok(changed > 0)
    }

    /// Every `(namespace, version)` that holds at least one node, ordered by namespace and
    /// version. `crate::registered_graph::registered_graphs` reads the registered graphs of a
    /// workspace from it.
    pub fn graph_scopes(&self) -> Result<Vec<(String, String)>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT namespace, version FROM nodes ORDER BY namespace, version")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Counts sources, nodes, and edges for `(namespace, version)`.
    pub fn counts(&self, namespace: &str, version: &str) -> Result<SnapshotCounts, StoreError> {
        let sources: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM sources WHERE namespace = ?1 AND version = ?2",
            [namespace, version],
            |r| r.get(0),
        )?;
        let nodes: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM nodes WHERE namespace = ?1 AND version = ?2",
            [namespace, version],
            |r| r.get(0),
        )?;
        let edges: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM edges WHERE namespace = ?1 AND version = ?2",
            [namespace, version],
            |r| r.get(0),
        )?;
        Ok(SnapshotCounts {
            sources: sources as usize,
            nodes: nodes as usize,
            edges: edges as usize,
        })
    }

    /// Loads back a full `GraphSnapshot` for `(namespace, version)`, or `None` if empty.
    pub fn load_snapshot(
        &self,
        namespace: &str,
        version: &str,
    ) -> Result<Option<GraphSnapshot>, StoreError> {
        self.with_consistent_read(|store| store.load_snapshot_unpinned(namespace, version))
    }

    fn load_snapshot_unpinned(
        &self,
        namespace: &str,
        version: &str,
    ) -> Result<Option<GraphSnapshot>, StoreError> {
        let c = self.counts(namespace, version)?;
        if c.sources == 0 && c.nodes == 0 && c.edges == 0 {
            return Ok(None);
        }

        let mut sources = Vec::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT namespace, version, type, source_key, title, location, revision, digest, metadata
                 FROM sources
                 WHERE namespace = ?1 AND version = ?2
                 ORDER BY id",
            )?;
            let rows = stmt.query_map([namespace, version], |r| {
                let ns: String = r.get(0)?;
                let ver: String = r.get(1)?;
                let ty: String = r.get(2)?;
                let key: String = r.get(3)?;
                let title: String = r.get(4)?;
                let location: Option<String> = r.get(5)?;
                let revision: Option<String> = r.get(6)?;
                let digest: Option<String> = r.get(7)?;
                let meta_raw: String = r.get(8)?;
                Ok((
                    ns, ver, ty, key, title, location, revision, digest, meta_raw,
                ))
            })?;
            for row in rows {
                let (ns, ver, ty, key, title, location, revision, digest, meta_raw) = row?;
                let meta: Value = serde_json::from_str(&meta_raw)
                    .map_err(|e| StoreError::new(format!("KNOWLEDGE_SNAPSHOT_INVALID: {e}")))?;
                let mut m = Map::new();
                m.insert("namespace".to_string(), Value::String(ns));
                m.insert("version".to_string(), Value::String(ver));
                m.insert("type".to_string(), Value::String(ty));
                m.insert("key".to_string(), Value::String(key));
                m.insert("title".to_string(), Value::String(title));
                m.insert(
                    "location".to_string(),
                    location.map_or(Value::Null, Value::String),
                );
                m.insert(
                    "revision".to_string(),
                    revision.map_or(Value::Null, Value::String),
                );
                m.insert(
                    "digest".to_string(),
                    digest.map_or(Value::Null, Value::String),
                );
                m.insert("metadata".to_string(), meta);
                sources.push(Value::Object(m));
            }
        }

        let mut nodes = Vec::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT id, namespace, version, type, node_key, label, metadata
                 FROM nodes
                 WHERE namespace = ?1 AND version = ?2
                 ORDER BY id",
            )?;
            let mut link_stmt = self.conn.prepare(
                "SELECT source_id FROM node_sources WHERE node_id = ?1 ORDER BY source_id",
            )?;
            let rows = stmt.query_map([namespace, version], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                ))
            })?;
            for row in rows {
                let (id, ns, ver, ty, key, label, meta_raw) = row?;
                let meta: Value = serde_json::from_str(&meta_raw)
                    .map_err(|e| StoreError::new(format!("KNOWLEDGE_SNAPSHOT_INVALID: {e}")))?;
                let sids: Vec<Value> = link_stmt
                    .query_map([&id], |r| r.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?
                    .into_iter()
                    .map(Value::String)
                    .collect();
                let mut m = Map::new();
                m.insert("namespace".to_string(), Value::String(ns));
                m.insert("version".to_string(), Value::String(ver));
                m.insert("type".to_string(), Value::String(ty));
                m.insert("key".to_string(), Value::String(key));
                m.insert("label".to_string(), Value::String(label));
                m.insert("source_ids".to_string(), Value::Array(sids));
                m.insert("metadata".to_string(), meta);
                nodes.push(Value::Object(m));
            }
        }

        let mut edges = Vec::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT id, namespace, version, relation, from_node_id, to_node_id, metadata
                 FROM edges
                 WHERE namespace = ?1 AND version = ?2
                 ORDER BY id",
            )?;
            let mut link_stmt = self.conn.prepare(
                "SELECT source_id FROM edge_sources WHERE edge_id = ?1 ORDER BY source_id",
            )?;
            let rows = stmt.query_map([namespace, version], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                ))
            })?;
            for row in rows {
                let (id, ns, ver, rel, from, to, meta_raw) = row?;
                let meta: Value = serde_json::from_str(&meta_raw)
                    .map_err(|e| StoreError::new(format!("KNOWLEDGE_SNAPSHOT_INVALID: {e}")))?;
                let sids: Vec<Value> = link_stmt
                    .query_map([&id], |r| r.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?
                    .into_iter()
                    .map(Value::String)
                    .collect();
                let mut m = Map::new();
                m.insert("namespace".to_string(), Value::String(ns));
                m.insert("version".to_string(), Value::String(ver));
                m.insert("relation".to_string(), Value::String(rel));
                m.insert("from".to_string(), Value::String(from));
                m.insert("to".to_string(), Value::String(to));
                m.insert("source_ids".to_string(), Value::Array(sids));
                m.insert("metadata".to_string(), meta);
                edges.push(Value::Object(m));
            }
        }

        let snap = GraphSnapshot::new(namespace, version, sources, nodes, edges)?;
        Ok(Some(snap))
    }

    /// Executes a bounded graph query, mirroring `Graph::query` in `src/Knowledge/Graph.php`.
    pub fn query(&self, query: &GraphQuery) -> Result<GraphResult, StoreError> {
        self.with_consistent_read(|store| store.query_unpinned(query))
    }

    fn query_unpinned(&self, query: &GraphQuery) -> Result<GraphResult, StoreError> {
        let seeds = self.seed_ids(query)?;
        if seeds.is_empty() {
            return Ok(GraphResult {
                namespace: query.namespace.clone(),
                version: query.version.clone(),
                concept: query.concept.clone(),
                nodes: Vec::new(),
                edges: Vec::new(),
                truncated: false,
            });
        }

        let limit = query.limit as usize;
        let mut visited: Vec<String> = Vec::new();
        let mut visited_set: HashSet<String> = HashSet::new();
        let mut frontier: Vec<String> = seeds;
        let mut edge_rows: BTreeMap<String, RawEdgeRow> = BTreeMap::new();
        let mut truncated = false;

        for depth in 0..=query.depth {
            if frontier.is_empty() {
                break;
            }
            for id in &frontier {
                if !visited_set.contains(id) {
                    if visited.len() < limit {
                        visited_set.insert(id.clone());
                        visited.push(id.clone());
                    } else {
                        truncated = true;
                    }
                }
            }

            if depth == query.depth {
                break;
            }

            let edges = self.edges_for(query, &frontier)?;
            if visited.len() >= limit {
                for edge in &edges {
                    if !visited_set.contains(&edge.from) || !visited_set.contains(&edge.to) {
                        truncated = true;
                        break;
                    }
                }
                break;
            }

            let mut next_frontier: Vec<String> = Vec::new();
            let mut next_seen: HashSet<String> = HashSet::new();
            for edge in edges {
                let from = edge.from.clone();
                let to = edge.to.clone();
                edge_rows.insert(edge.id.clone(), edge);
                for nid in [from, to] {
                    if !visited_set.contains(&nid) && next_seen.insert(nid.clone()) {
                        next_frontier.push(nid);
                    }
                }
            }
            frontier = next_frontier;
        }

        let node_rows = self.nodes_by_id(&visited)?;
        let included: HashSet<&str> = node_rows.iter().map(|n| n.id.as_str()).collect();
        let mut filtered_edges: Vec<RawEdgeRow> = edge_rows
            .into_values()
            .filter(|e| included.contains(e.from.as_str()) && included.contains(e.to.as_str()))
            .collect();
        filtered_edges.sort_by(|a, b| (&a.relation, &a.id).cmp(&(&b.relation, &b.id)));

        let nodes = self.attach_node_sources(&node_rows)?;
        let edges = self.attach_edge_sources(&filtered_edges)?;

        Ok(GraphResult {
            namespace: query.namespace.clone(),
            version: query.version.clone(),
            concept: query.concept.clone(),
            nodes,
            edges,
            truncated,
        })
    }

    /// Bounded workspace overview, mirroring `Graph::overview`.
    pub fn overview(
        &self,
        namespace: &str,
        version: &str,
        limit: usize,
    ) -> Result<GraphOverview, StoreError> {
        self.with_consistent_read(|store| store.overview_unpinned(namespace, version, limit))
    }

    fn overview_unpinned(
        &self,
        namespace: &str,
        version: &str,
        limit: usize,
    ) -> Result<GraphOverview, StoreError> {
        if !(1..=40).contains(&limit) {
            return Err(StoreError::new(
                "KNOWLEDGE_LIMIT_INVALID: Limit must be between 1 and 40.",
            ));
        }

        let mut stmt = self.conn.prepare(
            "SELECT id, type, node_key, label, metadata FROM nodes
             WHERE namespace = ?1 AND version = ?2
             ORDER BY CASE type
                 WHEN 'blocker' THEN 0
                 WHEN 'task' THEN 1
                 WHEN 'run' THEN 2
                 WHEN 'acceptance_test' THEN 3
                 ELSE 4
             END, type, label, id",
        )?;
        let all_nodes: Vec<RawNodeRow> = stmt
            .query_map([namespace, version], |r| {
                Ok(RawNodeRow {
                    id: r.get(0)?,
                    ty: r.get(1)?,
                    key: r.get(2)?,
                    label: r.get(3)?,
                    metadata: r.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let truncated = all_nodes.len() > limit;
        let chosen: Vec<RawNodeRow> = all_nodes.into_iter().take(limit).collect();
        let included: HashSet<&str> = chosen.iter().map(|n| n.id.as_str()).collect();

        let mut estmt = self.conn.prepare(
            "SELECT id, relation, from_node_id, to_node_id, metadata FROM edges
             WHERE namespace = ?1 AND version = ?2
             ORDER BY relation, id",
        )?;
        let edges_raw: Vec<RawEdgeRow> = estmt
            .query_map([namespace, version], |r| {
                Ok(RawEdgeRow {
                    id: r.get(0)?,
                    relation: r.get(1)?,
                    from: r.get(2)?,
                    to: r.get(3)?,
                    metadata: r.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .filter(|e| included.contains(e.from.as_str()) && included.contains(e.to.as_str()))
            .collect();

        Ok(GraphOverview {
            nodes: self.attach_node_sources(&chosen)?,
            edges: self.attach_edge_sources(&edges_raw)?,
            truncated,
        })
    }

    fn seed_ids(&self, query: &GraphQuery) -> Result<Vec<String>, StoreError> {
        let mut exact = self.conn.prepare(
            "SELECT id FROM nodes
             WHERE namespace = ?1 AND version = ?2
               AND (lower(node_key) = lower(?3) OR lower(label) = lower(?3))
             ORDER BY type, node_key
             LIMIT 5",
        )?;
        let ids: Vec<String> = exact
            .query_map([&query.namespace, &query.version, &query.concept], |r| {
                r.get(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        if !ids.is_empty() {
            return Ok(ids);
        }

        let escaped = query
            .concept
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let term = format!("%{escaped}%");
        let mut like = self.conn.prepare(
            "SELECT id FROM nodes
             WHERE namespace = ?1 AND version = ?2
               AND (lower(node_key) LIKE lower(?3) ESCAPE '\\' OR lower(label) LIKE lower(?3) ESCAPE '\\')
             ORDER BY type, node_key
             LIMIT 5",
        )?;
        let like_ids: Vec<String> = like
            .query_map([&query.namespace, &query.version, &term], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(like_ids)
    }

    fn edges_for(
        &self,
        query: &GraphQuery,
        node_ids: &[String],
    ) -> Result<Vec<RawEdgeRow>, StoreError> {
        if node_ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut params: Vec<String> = Vec::new();
        params.push(query.namespace.clone());
        params.push(query.version.clone());

        let from_ph = make_placeholders(params.len() + 1, node_ids.len());
        params.extend(node_ids.iter().cloned());
        let to_ph = make_placeholders(params.len() + 1, node_ids.len());
        params.extend(node_ids.iter().cloned());

        let rel_sql = if query.relations.is_empty() {
            String::new()
        } else {
            let rel_ph = make_placeholders(params.len() + 1, query.relations.len());
            params.extend(query.relations.iter().cloned());
            format!(" AND relation IN ({rel_ph})")
        };

        let sql = format!(
            "SELECT id, relation, from_node_id, to_node_id, metadata FROM edges
             WHERE namespace = ?1 AND version = ?2
               AND (from_node_id IN ({from_ph}) OR to_node_id IN ({to_ph})){rel_sql}
             ORDER BY relation, id"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params_from_iter(params.iter()), |r| {
                Ok(RawEdgeRow {
                    id: r.get(0)?,
                    relation: r.get(1)?,
                    from: r.get(2)?,
                    to: r.get(3)?,
                    metadata: r.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    fn nodes_by_id(&self, ids: &[String]) -> Result<Vec<RawNodeRow>, StoreError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let ph = make_placeholders(1, ids.len());
        let sql = format!(
            "SELECT id, type, node_key, label, metadata FROM nodes
             WHERE id IN ({ph})
             ORDER BY type, label, id"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params_from_iter(ids.iter()), |r| {
                Ok(RawNodeRow {
                    id: r.get(0)?,
                    ty: r.get(1)?,
                    key: r.get(2)?,
                    label: r.get(3)?,
                    metadata: r.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    fn fetch_sources_by_owner(
        &self,
        pivot: &str,
        fk: &str,
        owner_ids: &[String],
    ) -> Result<HashMap<String, Vec<Value>>, StoreError> {
        let mut by_owner: HashMap<String, Vec<Value>> = HashMap::new();
        if owner_ids.is_empty() {
            return Ok(by_owner);
        }
        for chunk in owner_ids.chunks(400) {
            let ph = make_placeholders(1, chunk.len());
            let sql = format!(
                "SELECT {pivot}.{fk} AS owner_id, sources.id, sources.namespace, sources.version,
                        sources.type, sources.source_key, sources.title, sources.location,
                        sources.revision, sources.digest, sources.metadata
                 FROM sources
                 JOIN {pivot} ON {pivot}.source_id = sources.id
                 WHERE {pivot}.{fk} IN ({ph})
                 ORDER BY sources.type, sources.source_key, sources.id"
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk.iter()), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, Option<String>>(8)?,
                    r.get::<_, Option<String>>(9)?,
                    r.get::<_, String>(10)?,
                ))
            })?;
            for row in rows {
                let (
                    owner_id,
                    id,
                    namespace,
                    version,
                    ty,
                    key,
                    title,
                    location,
                    revision,
                    digest,
                    meta_raw,
                ) = row?;
                let meta: Value = serde_json::from_str(&meta_raw)
                    .map_err(|e| StoreError::new(format!("KNOWLEDGE_SNAPSHOT_INVALID: {e}")))?;
                let mut m = Map::new();
                m.insert("id".to_string(), Value::String(id));
                m.insert("namespace".to_string(), Value::String(namespace));
                m.insert("version".to_string(), Value::String(version));
                m.insert("type".to_string(), Value::String(ty));
                m.insert("key".to_string(), Value::String(key));
                m.insert("title".to_string(), Value::String(title));
                m.insert(
                    "location".to_string(),
                    location.map_or(Value::Null, Value::String),
                );
                m.insert(
                    "revision".to_string(),
                    revision.map_or(Value::Null, Value::String),
                );
                m.insert(
                    "digest".to_string(),
                    digest.map_or(Value::Null, Value::String),
                );
                m.insert("metadata".to_string(), meta);
                by_owner.entry(owner_id).or_default().push(Value::Object(m));
            }
        }
        Ok(by_owner)
    }

    fn attach_node_sources(&self, rows: &[RawNodeRow]) -> Result<Vec<Value>, StoreError> {
        let ids: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
        let mut by_owner = self.fetch_sources_by_owner("node_sources", "node_id", &ids)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let meta: Value = serde_json::from_str(&row.metadata)
                .map_err(|e| StoreError::new(format!("KNOWLEDGE_SNAPSHOT_INVALID: {e}")))?;
            let sources = by_owner.remove(&row.id).unwrap_or_default();
            let mut m = Map::new();
            m.insert("id".to_string(), Value::String(row.id.clone()));
            m.insert("type".to_string(), Value::String(row.ty.clone()));
            m.insert("key".to_string(), Value::String(row.key.clone()));
            m.insert("label".to_string(), Value::String(row.label.clone()));
            m.insert("metadata".to_string(), meta);
            m.insert("sources".to_string(), Value::Array(sources));
            out.push(Value::Object(m));
        }
        Ok(out)
    }

    fn attach_edge_sources(&self, rows: &[RawEdgeRow]) -> Result<Vec<Value>, StoreError> {
        let ids: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
        let mut by_owner = self.fetch_sources_by_owner("edge_sources", "edge_id", &ids)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let meta: Value = serde_json::from_str(&row.metadata)
                .map_err(|e| StoreError::new(format!("KNOWLEDGE_SNAPSHOT_INVALID: {e}")))?;
            let sources = by_owner.remove(&row.id).unwrap_or_default();
            let mut m = Map::new();
            m.insert("id".to_string(), Value::String(row.id.clone()));
            m.insert("relation".to_string(), Value::String(row.relation.clone()));
            m.insert("from".to_string(), Value::String(row.from.clone()));
            m.insert("to".to_string(), Value::String(row.to.clone()));
            m.insert("metadata".to_string(), meta);
            m.insert("sources".to_string(), Value::Array(sources));
            out.push(Value::Object(m));
        }
        Ok(out)
    }
}

struct RawNodeRow {
    id: String,
    ty: String,
    key: String,
    label: String,
    metadata: String,
}

struct RawEdgeRow {
    id: String,
    relation: String,
    from: String,
    to: String,
    metadata: String,
}

fn make_placeholders(start_idx: usize, count: usize) -> String {
    (start_idx..start_idx + count)
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Splits a SQLite graph namespace into its manifest namespace name and optional workspace.
/// Returns `None` for namespaces outside the three graph namespaces.
fn split_scoped_namespace(namespace: &str) -> Option<(&'static str, Option<&str>)> {
    for name in ["framework", "application", "work"] {
        if namespace == name {
            return Some((name, None));
        }
        if let Some(ws) = namespace
            .strip_prefix(name)
            .and_then(|rest| rest.strip_prefix(':'))
        {
            return Some((name, Some(ws)));
        }
    }
    None
}

fn write_snapshot_in_tx(
    tx: &rusqlite::Transaction<'_>,
    snapshot: &GraphSnapshot,
) -> Result<(), StoreError> {
    for table in ["edges", "nodes", "sources"] {
        tx.execute(
            &format!("DELETE FROM {table} WHERE namespace = ?1 AND version = ?2"),
            [&snapshot.namespace, &snapshot.version],
        )?;
    }

    {
        let mut stmt = tx.prepare(
            "INSERT INTO sources (id, namespace, version, type, source_key, title, location, revision, digest, metadata)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )?;
        for s in &snapshot.sources {
            let ns = s["namespace"].as_str().unwrap_or("");
            let ver = s["version"].as_str().unwrap_or("");
            let ty = s["type"].as_str().unwrap_or("");
            let key = s["key"].as_str().unwrap_or("");
            let title = s["title"].as_str().unwrap_or("");
            let location = s.get("location").and_then(Value::as_str);
            let revision = s.get("revision").and_then(Value::as_str);
            let digest = s.get("digest").and_then(Value::as_str);
            let meta =
                serde_json::to_string(s.get("metadata").unwrap_or(&Value::Array(Vec::new())))
                    .map_err(|e| StoreError::new(format!("KNOWLEDGE_SNAPSHOT_INVALID: {e}")))?;
            let id = source_id(ns, ver, ty, key);
            stmt.execute(rusqlite::params![
                id, ns, ver, ty, key, title, location, revision, digest, meta
            ])?;
        }
    }

    {
        let mut nstmt = tx.prepare(
            "INSERT INTO nodes (id, namespace, version, type, node_key, label, metadata)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        let mut lstmt =
            tx.prepare("INSERT INTO node_sources (node_id, source_id) VALUES (?1, ?2)")?;
        for n in &snapshot.nodes {
            let ns = n["namespace"].as_str().unwrap_or("");
            let ver = n["version"].as_str().unwrap_or("");
            let ty = n["type"].as_str().unwrap_or("");
            let key = n["key"].as_str().unwrap_or("");
            let label = n["label"].as_str().unwrap_or("");
            let meta =
                serde_json::to_string(n.get("metadata").unwrap_or(&Value::Array(Vec::new())))
                    .map_err(|e| StoreError::new(format!("KNOWLEDGE_SNAPSHOT_INVALID: {e}")))?;
            let id = node_id(ns, ver, ty, key);
            nstmt.execute(rusqlite::params![id, ns, ver, ty, key, label, meta])?;

            let mut seen = HashSet::new();
            if let Some(sids) = n.get("source_ids").and_then(Value::as_array) {
                for sid in sids {
                    if let Some(s) = sid.as_str()
                        && seen.insert(s)
                    {
                        lstmt.execute(rusqlite::params![id, s])?;
                    }
                }
            }
        }
    }

    {
        let mut estmt = tx.prepare(
            "INSERT INTO edges (id, namespace, version, relation, from_node_id, to_node_id, metadata)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        let mut lstmt =
            tx.prepare("INSERT INTO edge_sources (edge_id, source_id) VALUES (?1, ?2)")?;
        for e in &snapshot.edges {
            let ns = e["namespace"].as_str().unwrap_or("");
            let ver = e["version"].as_str().unwrap_or("");
            let rel = e["relation"].as_str().unwrap_or("");
            let from = e["from"].as_str().unwrap_or("");
            let to = e["to"].as_str().unwrap_or("");
            let meta =
                serde_json::to_string(e.get("metadata").unwrap_or(&Value::Array(Vec::new())))
                    .map_err(|e| StoreError::new(format!("KNOWLEDGE_SNAPSHOT_INVALID: {e}")))?;
            let id = edge_id(ns, ver, rel, from, to);
            estmt.execute(rusqlite::params![id, ns, ver, rel, from, to, meta])?;

            let mut seen = HashSet::new();
            if let Some(sids) = e.get("source_ids").and_then(Value::as_array) {
                for sid in sids {
                    if let Some(s) = sid.as_str()
                        && seen.insert(s)
                    {
                        lstmt.execute(rusqlite::params![id, s])?;
                    }
                }
            }
        }
    }

    Ok(())
}

fn write_manifest_in_tx(
    tx: &rusqlite::Transaction<'_>,
    manifest: &SourceManifest,
) -> Result<(), StoreError> {
    let meta = serde_json::to_string(&manifest.metadata)
        .map_err(|e| StoreError::new(format!("KNOWLEDGE_MANIFEST_INVALID: {e}")))?;
    tx.execute(
        "INSERT INTO source_manifests (
            workspace_id, namespace, scope_version, revision, lock_hash,
            package_name, package_version, docs_revision, compatibility,
            observed_at, watermark, status, snapshot_sha256, manifest_sha256, metadata
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
         ON CONFLICT(workspace_id, namespace, scope_version) DO UPDATE SET
            revision = excluded.revision,
            lock_hash = excluded.lock_hash,
            package_name = excluded.package_name,
            package_version = excluded.package_version,
            docs_revision = excluded.docs_revision,
            compatibility = excluded.compatibility,
            observed_at = excluded.observed_at,
            watermark = excluded.watermark,
            status = excluded.status,
            snapshot_sha256 = excluded.snapshot_sha256,
            manifest_sha256 = excluded.manifest_sha256,
            metadata = excluded.metadata",
        rusqlite::params![
            manifest.workspace_id,
            manifest.namespace.as_str(),
            manifest.scope_version,
            manifest.revision,
            manifest.lock_hash,
            manifest.package_name,
            manifest.package_version,
            manifest.docs_revision,
            manifest.compatibility.as_str(),
            manifest.observed_at,
            manifest.watermark,
            manifest.status.as_str(),
            manifest.snapshot_sha256,
            manifest.manifest_sha256,
            meta,
        ],
    )?;
    Ok(())
}

fn decode_manifest_row(
    r: &rusqlite::Row<'_>,
) -> rusqlite::Result<Result<SourceManifest, StoreError>> {
    let workspace_id: String = r.get(0)?;
    let ns_raw: String = r.get(1)?;
    let scope_version: String = r.get(2)?;
    let revision: String = r.get(3)?;
    let lock_hash: Option<String> = r.get(4)?;
    let package_name: Option<String> = r.get(5)?;
    let package_version: Option<String> = r.get(6)?;
    let docs_revision: Option<String> = r.get(7)?;
    let compat_raw: String = r.get(8)?;
    let observed_at: String = r.get(9)?;
    let watermark: Option<String> = r.get(10)?;
    let status_raw: String = r.get(11)?;
    let snapshot_sha256: String = r.get(12)?;
    let manifest_sha256: String = r.get(13)?;
    let meta_raw: String = r.get(14)?;

    let parsed = (|| -> Result<SourceManifest, StoreError> {
        let namespace = GraphNamespace::parse(&ns_raw)?;
        let compatibility = VersionCompatibility::parse(&compat_raw)?;
        let status = SourceStatus::parse(&status_raw)?;
        let metadata: Value = serde_json::from_str(&meta_raw)
            .map_err(|e| StoreError::new(format!("KNOWLEDGE_MANIFEST_INVALID: {e}")))?;
        Ok(SourceManifest {
            workspace_id,
            namespace,
            scope_version,
            revision,
            lock_hash,
            package_name,
            package_version,
            docs_revision,
            compatibility,
            observed_at,
            watermark,
            status,
            snapshot_sha256,
            manifest_sha256,
            metadata,
        })
    })();
    Ok(parsed)
}
