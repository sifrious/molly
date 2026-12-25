//! The graph store's SQL schema, ported from `src/Knowledge/GraphSchema.php`.

/// Current SQLite schema version (`GraphSchema::VERSION`).
pub const VERSION: i64 = 1;

/// Metadata key storing the schema version (`GraphSchema::METADATA_KEY`).
pub const METADATA_KEY: &str = "schema_version";

/// Busy wait budget in milliseconds (`GraphSchema::BUSY_TIMEOUT_MS`).
pub const BUSY_TIMEOUT_MS: u64 = 5000;

/// Journal mode for file-backed SQLite stores (`GraphSchema::JOURNAL_MODE`).
pub const JOURNAL_MODE: &str = "WAL";

/// The string that `GraphSchema::ddl()` in `src/Knowledge/GraphSchema.php` returns, byte for
/// byte.
pub const DDL: &str = concat!(
    "CREATE TABLE IF NOT EXISTS sources (\n",
    "    id TEXT PRIMARY KEY, namespace TEXT NOT NULL, version TEXT NOT NULL,\n",
    "    type TEXT NOT NULL, source_key TEXT NOT NULL, title TEXT NOT NULL,\n",
    "    location TEXT, revision TEXT, digest TEXT, metadata TEXT NOT NULL\n",
    ");\n",
    "CREATE UNIQUE INDEX IF NOT EXISTS sources_scope_key ON sources(namespace, version, type, source_key);\n",
    "CREATE TABLE IF NOT EXISTS nodes (\n",
    "    id TEXT PRIMARY KEY, namespace TEXT NOT NULL, version TEXT NOT NULL,\n",
    "    type TEXT NOT NULL, node_key TEXT NOT NULL, label TEXT NOT NULL, metadata TEXT NOT NULL\n",
    ");\n",
    "CREATE UNIQUE INDEX IF NOT EXISTS nodes_scope_key ON nodes(namespace, version, type, node_key);\n",
    "CREATE INDEX IF NOT EXISTS nodes_label ON nodes(namespace, version, label);\n",
    "CREATE TABLE IF NOT EXISTS edges (\n",
    "    id TEXT PRIMARY KEY, namespace TEXT NOT NULL, version TEXT NOT NULL,\n",
    "    relation TEXT NOT NULL, from_node_id TEXT NOT NULL, to_node_id TEXT NOT NULL, metadata TEXT NOT NULL,\n",
    "    FOREIGN KEY(from_node_id) REFERENCES nodes(id) ON DELETE CASCADE,\n",
    "    FOREIGN KEY(to_node_id) REFERENCES nodes(id) ON DELETE CASCADE\n",
    ");\n",
    "CREATE UNIQUE INDEX IF NOT EXISTS edges_scope_key ON edges(namespace, version, relation, from_node_id, to_node_id);\n",
    "CREATE TABLE IF NOT EXISTS node_sources (\n",
    "    node_id TEXT NOT NULL, source_id TEXT NOT NULL,\n",
    "    PRIMARY KEY(node_id, source_id),\n",
    "    FOREIGN KEY(node_id) REFERENCES nodes(id) ON DELETE CASCADE,\n",
    "    FOREIGN KEY(source_id) REFERENCES sources(id) ON DELETE CASCADE\n",
    ");\n",
    "CREATE TABLE IF NOT EXISTS edge_sources (\n",
    "    edge_id TEXT NOT NULL, source_id TEXT NOT NULL,\n",
    "    PRIMARY KEY(edge_id, source_id),\n",
    "    FOREIGN KEY(edge_id) REFERENCES edges(id) ON DELETE CASCADE,\n",
    "    FOREIGN KEY(source_id) REFERENCES sources(id) ON DELETE CASCADE\n",
    ");\n",
    "CREATE TABLE IF NOT EXISTS schema_metadata (\n",
    "    key TEXT PRIMARY KEY,\n",
    "    value TEXT NOT NULL\n",
    ");",
);

/// Additive DDL for independently versioned, authorized, content-addressed source manifests
/// (one latest-pointer row per `workspace_id`, `namespace`, `scope_version`; republishing a scope
/// replaces that row)
/// across the three graph namespaces (`framework`, `application`, `work`).
/// Compatible with `schema_version = 1` readers.
pub const MANIFEST_DDL: &str = concat!(
    "CREATE TABLE IF NOT EXISTS source_manifests (\n",
    "    workspace_id TEXT NOT NULL,\n",
    "    namespace TEXT NOT NULL,\n",
    "    scope_version TEXT NOT NULL,\n",
    "    revision TEXT NOT NULL,\n",
    "    lock_hash TEXT,\n",
    "    package_name TEXT,\n",
    "    package_version TEXT,\n",
    "    docs_revision TEXT,\n",
    "    compatibility TEXT NOT NULL,\n",
    "    observed_at TEXT NOT NULL,\n",
    "    watermark TEXT,\n",
    "    status TEXT NOT NULL,\n",
    "    snapshot_sha256 TEXT NOT NULL,\n",
    "    manifest_sha256 TEXT NOT NULL,\n",
    "    metadata TEXT NOT NULL,\n",
    "    PRIMARY KEY(workspace_id, namespace, scope_version)\n",
    ");\n",
    "CREATE INDEX IF NOT EXISTS source_manifests_workspace_ns\n",
    "    ON source_manifests(workspace_id, namespace);",
);

/// Additive DDL for what each application index changed: one `index_history` row for every
/// publication, and one `source_history` row for each file that it added, changed or removed.
/// Compatible with `schema_version = 1` readers.
pub const HISTORY_DDL: &str = concat!(
    "CREATE TABLE IF NOT EXISTS index_history (\n",
    "    id INTEGER PRIMARY KEY AUTOINCREMENT,\n",
    "    workspace_id TEXT NOT NULL,\n",
    "    namespace TEXT NOT NULL,\n",
    "    scope_version TEXT NOT NULL,\n",
    "    from_revision TEXT,\n",
    "    from_source TEXT,\n",
    "    to_revision TEXT NOT NULL,\n",
    "    to_source TEXT,\n",
    "    ref TEXT,\n",
    "    indexer_version TEXT,\n",
    "    observed_at TEXT NOT NULL,\n",
    "    added INTEGER NOT NULL,\n",
    "    changed INTEGER NOT NULL,\n",
    "    removed INTEGER NOT NULL,\n",
    "    manifest_sha256 TEXT NOT NULL\n",
    ");\n",
    "CREATE INDEX IF NOT EXISTS index_history_scope\n",
    "    ON index_history(workspace_id, namespace, scope_version, id);\n",
    "CREATE TABLE IF NOT EXISTS source_history (\n",
    "    history_id INTEGER NOT NULL,\n",
    "    path TEXT NOT NULL,\n",
    "    change TEXT NOT NULL,\n",
    "    before_sha256 TEXT,\n",
    "    after_sha256 TEXT,\n",
    "    PRIMARY KEY(history_id, path),\n",
    "    FOREIGN KEY(history_id) REFERENCES index_history(id) ON DELETE CASCADE\n",
    ");",
);

/// The tables that Rust adds to a store that PHP or an older Molly made.
pub const ADDITIVE_TABLES: [&str; 3] = ["source_manifests", "index_history", "source_history"];
