//! Deterministic, standalone Rust application symbol and dependency indexing and retrieval
//! under `GraphNamespace::Application` (`application:<workspace_id>`) (MME-9363 / MME-9525).
//!
//! Indexes allowlisted, tracked workspace source files for a frozen revision into
//! `.molly/knowledge.sqlite` via `KnowledgeStore::publish_snapshot_with_manifest`.
//! Produces deterministic file/symbol/route/binding/test nodes, static and explicitly
//! unresolved dependency edges, exact line/byte spans, and SHA-256 content provenance.
//! Never boots PHP, never makes network calls, and never silently invents dynamic edges.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::evidence::{EvidenceItem, EvidenceSourceRef};
use crate::graph_query::GraphQuery;
use crate::graph_snapshot::GraphSnapshot;
use crate::namespaces::{
    GraphNamespace, SourceManifest, SourceStatus, VersionCompatibility, scoped_namespace,
};
use crate::record_ids::{node_id, source_id};
use crate::store::{KnowledgeStore, StoreError};

mod blade;
mod laravel;
mod views;

/// Canonical SQLite `version` key for the active application index snapshot of a workspace.
///
/// Re-indexing a workspace at a new revision atomically replaces all rows and updates the
/// manifest's `revision` field, so stale revision checks return `SourceStatus::Stale` and
/// deleted/renamed files and their dependent edges are invalidated immediately.
pub const APP_SCOPE_VERSION: &str = "workspace";

/// Default maximum source file size indexed (512 KiB).
pub const DEFAULT_MAX_FILE_BYTES: usize = 512 * 1024;

/// Default directory names excluded from workspace indexing.
const DEFAULT_IGNORED_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    ".molly",
    ".idea",
    ".vscode",
    ".cache",
    ".next",
    "vendor",
    "node_modules",
    "storage",
    "target",
    "dist",
    "build",
    "coverage",
];

/// Exact 1-based line and 0-based byte span within a source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SourceSpan {
    pub start_line: usize,
    pub end_line: usize,
    pub start_byte: usize,
    pub end_byte: usize,
}

impl SourceSpan {
    /// Formats the span as `L<start>-L<end>`.
    pub fn format_lines(self) -> String {
        format!("L{}-L{}", self.start_line, self.end_line)
    }
}

/// How an edge or symbol reference was resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolutionKind {
    Static,
    RuntimeObserved,
    Unresolved,
}

impl ResolutionKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::RuntimeObserved => "runtime_observed",
            Self::Unresolved => "unresolved",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "static" => Self::Static,
            "runtime_observed" => Self::RuntimeObserved,
            _ => Self::Unresolved,
        }
    }
}

/// One allowlisted workspace source file supplied for indexing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSourceFile {
    pub path: String,
    pub content: String,
}

/// Record of a file skipped during workspace collection, with the explicit reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedFile {
    pub path: String,
    pub reason: String,
}

/// Policy controlling which workspace files are collected for indexing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppIndexConfig {
    pub allowed_extensions: Vec<String>,
    pub allowed_prefixes: Vec<String>,
    pub extra_ignored_dirs: Vec<String>,
    pub max_file_bytes: usize,
}

impl Default for AppIndexConfig {
    fn default() -> Self {
        Self {
            allowed_extensions: vec!["php".to_string(), "rs".to_string()],
            allowed_prefixes: Vec::new(),
            extra_ignored_dirs: Vec::new(),
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
        }
    }
}

/// Deterministic output of scanning a workspace directory under `AppIndexConfig`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectedWorkspace {
    pub files: Vec<AppSourceFile>,
    pub skipped: Vec<SkippedFile>,
}

/// Summary statistics recorded when indexing an application workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicationIndexStats {
    pub files_indexed: usize,
    pub symbols_indexed: usize,
    pub routes_indexed: usize,
    pub tests_indexed: usize,
    pub resolved_edges: usize,
    pub unresolved_edges: usize,
    pub framework_seams: usize,
}

/// Output of `index_application`, combining the published manifest and indexing metrics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApplicationIndexReport {
    pub manifest: SourceManifest,
    pub stats: ApplicationIndexStats,
}

/// Compact edge summary surfaced alongside retrieved application evidence.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ApplicationEdgeSummary {
    pub relation: String,
    pub from: String,
    pub to: String,
    pub resolution: ResolutionKind,
    pub reason: Option<String>,
}

/// A cited application symbol, route, binding, test, or file evidence item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicationEvidence {
    pub node_id: String,
    pub kind: String,
    pub symbol: String,
    pub label: String,
    pub file_path: String,
    pub span: String,
    pub start_byte: usize,
    pub end_byte: usize,
    pub revision: String,
    pub resolution: ResolutionKind,
    pub content: String,
    pub content_sha256: String,
    pub source_id: String,
    pub related_edges: Vec<ApplicationEdgeSummary>,
}

impl ApplicationEvidence {
    /// Converts into a canonical v2 `EvidenceItem` compatible with `molly.evidence_pack.v2`.
    pub fn to_evidence_item(
        &self,
        selection_reason: impl Into<String>,
        mandatory: bool,
    ) -> EvidenceItem {
        EvidenceItem {
            id: format!("application:{}:{}", self.kind, self.symbol),
            namespace: GraphNamespace::Application,
            kind: self.kind.clone(),
            mandatory,
            source: EvidenceSourceRef {
                id: self.source_id.clone(),
                revision: self.revision.clone(),
                span: format!("{}:{}", self.file_path, self.span),
                sha256: self.content_sha256.clone(),
            },
            selection_reason: selection_reason.into(),
            content: self.content.clone(),
        }
    }
}

/// Result of retrieving application graph evidence for a workspace and frozen revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicationRetrievalResult {
    pub status: SourceStatus,
    pub workspace_id: String,
    pub expected_revision: String,
    pub indexed_revision: Option<String>,
    pub manifest_sha256: Option<String>,
    pub items: Vec<ApplicationEvidence>,
    pub unresolved_edges: Vec<ApplicationEdgeSummary>,
    pub truncated: bool,
    pub reason: String,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// Returns `true` if a relative path looks like a secret, private key, or local database
/// that must never be indexed by default.
pub fn is_secret_or_sensitive_path(rel_path: &str) -> bool {
    let normalized = rel_path.replace('\\', "/");
    let lower = normalized.to_ascii_lowercase();
    let file_name = lower.rsplit('/').next().unwrap_or(&lower);

    if file_name == ".env" || file_name.starts_with(".env.") {
        return true;
    }
    if matches!(
        file_name,
        "id_rsa" | "id_dsa" | "id_ecdsa" | "id_ed25519" | "authorized_keys" | ".npmrc" | ".pypirc"
    ) {
        return true;
    }
    for ext in [".pem", ".key", ".p12", ".pfx", ".jks", ".sqlite", ".db"] {
        if file_name.ends_with(ext) {
            return true;
        }
    }
    file_name.contains("secret") || file_name.contains("credential")
}

fn validate_relative_path(path: &str) -> Result<String, StoreError> {
    if path.trim().is_empty() {
        return Err(StoreError::from(
            "APP_PATH_INVALID: Source file path cannot be empty.".to_string(),
        ));
    }
    if path.contains('\0') {
        return Err(StoreError::from(format!(
            "APP_PATH_INVALID: Source file path '{path}' contains a NUL byte."
        )));
    }
    let normalized = path.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains(':') {
        return Err(StoreError::from(format!(
            "APP_PATH_INVALID: Source file path '{path}' must be relative to the workspace root."
        )));
    }
    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(StoreError::from(format!(
                "APP_PATH_INVALID: Source file path '{path}' contains disallowed segment '{seg}'."
            )));
        }
    }
    if is_secret_or_sensitive_path(&normalized) {
        return Err(StoreError::from(format!(
            "APP_SECRET_EXCLUDED: Refusing to index secret or sensitive path '{normalized}'."
        )));
    }
    Ok(normalized)
}

fn is_ignored_dir(rel_path: &str, name: &str, extra_ignored: &[String]) -> bool {
    if DEFAULT_IGNORED_DIRS.contains(&name) {
        return true;
    }
    if rel_path == "bootstrap/cache" {
        return true;
    }
    extra_ignored.iter().any(|d| d == name || d == rel_path)
}

/// Walks a workspace directory deterministically, enforcing symlink rejection, secret
/// exclusion, ignored-directory exclusion, and extension/prefix allowlists.
pub fn collect_workspace_files(
    root: &Path,
    config: &AppIndexConfig,
) -> Result<CollectedWorkspace, StoreError> {
    let root_meta = fs::symlink_metadata(root).map_err(|e| {
        StoreError::from(format!(
            "APP_WORKSPACE_INVALID: Unable to stat workspace root '{}': {e}",
            root.display()
        ))
    })?;
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return Err(StoreError::from(format!(
            "APP_WORKSPACE_INVALID: Workspace root '{}' must be a non-symlink directory.",
            root.display()
        )));
    }

    let mut files = Vec::new();
    let mut skipped = Vec::new();
    walk_dir(root, "", config, &mut files, &mut skipped)?;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    skipped.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(CollectedWorkspace { files, skipped })
}

fn walk_dir(
    dir: &Path,
    rel_prefix: &str,
    config: &AppIndexConfig,
    files: &mut Vec<AppSourceFile>,
    skipped: &mut Vec<SkippedFile>,
) -> Result<(), StoreError> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| {
            StoreError::from(format!(
                "APP_WORKSPACE_READ_ERROR: Unable to read directory '{}': {e}",
                dir.display()
            ))
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| {
            StoreError::from(format!(
                "APP_WORKSPACE_READ_ERROR: Unable to read directory entry in '{}': {e}",
                dir.display()
            ))
        })?;
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let name_os = entry.file_name();
        let Some(name) = name_os.to_str() else {
            continue;
        };
        let rel_path = if rel_prefix.is_empty() {
            name.to_string()
        } else {
            format!("{rel_prefix}/{name}")
        };
        let full_path = entry.path();
        let meta = match fs::symlink_metadata(&full_path) {
            Ok(m) => m,
            Err(_) => {
                skipped.push(SkippedFile {
                    path: rel_path,
                    reason: "unreadable".to_string(),
                });
                continue;
            }
        };
        if meta.file_type().is_symlink() {
            skipped.push(SkippedFile {
                path: rel_path,
                reason: "symlink".to_string(),
            });
            continue;
        }
        if meta.is_dir() {
            if is_ignored_dir(&rel_path, name, &config.extra_ignored_dirs) {
                skipped.push(SkippedFile {
                    path: rel_path,
                    reason: "ignored_dir".to_string(),
                });
                continue;
            }
            walk_dir(&full_path, &rel_path, config, files, skipped)?;
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        if is_secret_or_sensitive_path(&rel_path) {
            skipped.push(SkippedFile {
                path: rel_path,
                reason: "secret".to_string(),
            });
            continue;
        }
        if !config.allowed_prefixes.is_empty()
            && !config
                .allowed_prefixes
                .iter()
                .any(|p| rel_path == *p || rel_path.starts_with(&format!("{p}/")))
        {
            skipped.push(SkippedFile {
                path: rel_path,
                reason: "outside_allowed_prefix".to_string(),
            });
            continue;
        }
        let ext = Path::new(&rel_path)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if !config.allowed_extensions.is_empty()
            && !config
                .allowed_extensions
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(&ext))
        {
            skipped.push(SkippedFile {
                path: rel_path,
                reason: "unsupported_extension".to_string(),
            });
            continue;
        }
        if (meta.len() as usize) > config.max_file_bytes {
            skipped.push(SkippedFile {
                path: rel_path,
                reason: "exceeds_max_file_bytes".to_string(),
            });
            continue;
        }
        match fs::read_to_string(&full_path) {
            Ok(content) => files.push(AppSourceFile {
                path: rel_path,
                content,
            }),
            Err(_) => skipped.push(SkippedFile {
                path: rel_path,
                reason: "non_utf8_or_unreadable".to_string(),
            }),
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Deterministic structural extraction (PHP/Laravel + Rust)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct ExtractedSymbol {
    kind: String,
    key: String,
    label: String,
    file_path: String,
    span: SourceSpan,
    content: String,
    parent_key: Option<String>,
    metadata: BTreeMap<String, Value>,
}

#[derive(Debug, Clone)]
struct ExtractedRef {
    from_key: String,
    relation: String,
    target_key: String,
    resolution: ResolutionKind,
    reason: Option<String>,
    file_path: String,
    span: SourceSpan,
}

#[derive(Debug, Default)]
struct FileExtraction {
    symbols: Vec<ExtractedSymbol>,
    refs: Vec<ExtractedRef>,
    namespace: String,
    imports: BTreeMap<String, String>,
    classes: Vec<PhpClass>,
    bodies: Vec<PhpBody>,
}

/// Token range of one class body, kept so the Laravel rules can read it again.
#[derive(Debug)]
struct PhpClass {
    fqn: String,
    declaration: String,
    extends: Option<String>,
    start: usize,
    end: usize,
}

/// Token range of one method, function, or test body, with the receiver classes known inside it.
#[derive(Debug)]
struct PhpBody {
    owner_key: String,
    class_fqn: Option<String>,
    is_test: bool,
    declared_from: usize,
    start: usize,
    end: usize,
    types: ReceiverTypes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TokKind {
    Ident,
    Var,
    Str,
    Number,
    Punct,
}

#[derive(Debug, Clone)]
struct Token {
    kind: TokKind,
    text: String,
    start_byte: usize,
    end_byte: usize,
    start_line: usize,
    end_line: usize,
}

fn line_starts(src: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (idx, b) in src.bytes().enumerate() {
        if b == b'\n' {
            starts.push(idx + 1);
        }
    }
    starts
}

fn byte_to_line(starts: &[usize], byte_idx: usize) -> usize {
    match starts.binary_search(&byte_idx) {
        Ok(i) => i + 1,
        Err(i) => i.max(1),
    }
}

fn slice_lines(
    src: &str,
    starts: &[usize],
    start_line: usize,
    end_line: usize,
) -> (String, usize, usize) {
    let s_idx = start_line
        .saturating_sub(1)
        .min(starts.len().saturating_sub(1));
    let start_byte = starts[s_idx];
    let end_byte = if end_line < starts.len() {
        starts[end_line].saturating_sub(1).max(start_byte)
    } else {
        src.len()
    };
    let end_byte = end_byte.min(src.len());
    (
        safe_slice(src, start_byte, end_byte).to_string(),
        start_byte,
        end_byte,
    )
}

/// Byte length of the UTF-8 scalar starting with lead byte `b` (invalid leads count as 1).
fn utf8_scalar_len(b: u8) -> usize {
    match b {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1,
    }
}

/// Returns `src[start..end]` without panicking: out-of-range or non-char-boundary
/// indices are clamped to the nearest valid boundaries (fail-safe for snippets).
fn safe_slice(src: &str, start: usize, end: usize) -> &str {
    let len = src.len();
    let mut start = start.min(len);
    let mut end = end.min(len).max(start);
    while start > 0 && !src.is_char_boundary(start) {
        start -= 1;
    }
    while end < len && !src.is_char_boundary(end) {
        end += 1;
    }
    &src[start..end]
}

fn has_extension_ignore_case(path: &str, ext: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

fn tokenize_php(src: &str) -> Vec<Token> {
    let bytes = src.as_bytes();
    let starts = line_starts(src);
    let mut tokens = Vec::new();
    let mut i = 0usize;
    let n = bytes.len();

    while i < n {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // PHP open/close tags
        if b == b'<' && bytes[i..].starts_with(b"<?php") {
            i += 5;
            continue;
        }
        if b == b'<' && bytes[i..].starts_with(b"<?=") {
            i += 3;
            continue;
        }
        if b == b'?' && i + 1 < n && bytes[i + 1] == b'>' {
            i += 2;
            continue;
        }
        // Single-line comments // and # (except PHP 8 attributes #[...])
        if b == b'/' && i + 1 < n && bytes[i + 1] == b'/' {
            i += 2;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'#' && !(i + 1 < n && bytes[i + 1] == b'[') {
            i += 1;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Block comments /* ... */
        if b == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < n && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(n);
            continue;
        }
        // Heredoc and nowdoc: <<<TEXT, <<<"TEXT", <<<'TEXT'
        if b == b'<'
            && let Some(end) = heredoc_end(bytes, i)
        {
            tokens.push(Token {
                kind: TokKind::Str,
                text: safe_slice(src, i, end).to_string(),
                start_byte: i,
                end_byte: end,
                start_line: byte_to_line(&starts, i),
                end_line: byte_to_line(&starts, end.saturating_sub(1)),
            });
            let nowdoc = src[i + 3..end].trim_start().starts_with('\'');
            if !nowdoc {
                push_interpolated_code(src, i, end, &starts, &mut tokens);
            }
            i = end;
            continue;
        }
        // Strings '...' and "..."
        if b == b'\'' || b == b'"' {
            let quote = b;
            let start = i;
            i += 1;
            while i < n {
                if bytes[i] == b'\\' && i + 1 < n {
                    // Skip the backslash plus one full (possibly multibyte) character.
                    i += 1;
                    i += utf8_scalar_len(bytes[i]);
                    i = i.min(n);
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            tokens.push(Token {
                kind: TokKind::Str,
                text: safe_slice(src, start, i).to_string(),
                start_byte: start,
                end_byte: i,
                start_line: byte_to_line(&starts, start),
                end_line: byte_to_line(&starts, i.saturating_sub(1)),
            });
            if quote == b'"' {
                push_interpolated_code(src, start, i, &starts, &mut tokens);
            }
            continue;
        }
        // Variables $foo
        if b == b'$' && i + 1 < n && is_ident_start(bytes[i + 1]) {
            let start = i;
            i += 2;
            while i < n && is_ident_cont(bytes[i]) {
                i += 1;
            }
            tokens.push(Token {
                kind: TokKind::Var,
                text: safe_slice(src, start, i).to_string(),
                start_byte: start,
                end_byte: i,
                start_line: byte_to_line(&starts, start),
                end_line: byte_to_line(&starts, i.saturating_sub(1)),
            });
            continue;
        }
        // Identifiers
        if is_ident_start(b) {
            let start = i;
            i += 1;
            while i < n && is_ident_cont(bytes[i]) {
                i += 1;
            }
            tokens.push(Token {
                kind: TokKind::Ident,
                text: safe_slice(src, start, i).to_string(),
                start_byte: start,
                end_byte: i,
                start_line: byte_to_line(&starts, start),
                end_line: byte_to_line(&starts, i.saturating_sub(1)),
            });
            continue;
        }
        // Numbers
        if b.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < n && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            tokens.push(Token {
                kind: TokKind::Number,
                text: safe_slice(src, start, i).to_string(),
                start_byte: start,
                end_byte: i,
                start_line: byte_to_line(&starts, start),
                end_line: byte_to_line(&starts, i.saturating_sub(1)),
            });
            continue;
        }
        // Multi-char punctuation: ::, ->, =>, #[
        let start = i;
        // Compare bytes so a multibyte character right after punctuation can never
        // make the two-byte window land inside a UTF-8 scalar.
        let two = bytes.get(i..i + 2).unwrap_or(&[]);
        if matches!(two, b"::" | b"->" | b"=>" | b"#[") {
            i += 2;
        } else if b >= 0x80 {
            i = (i + utf8_scalar_len(b)).min(n);
        } else {
            i += 1;
        }
        tokens.push(Token {
            kind: TokKind::Punct,
            text: safe_slice(src, start, i).to_string(),
            start_byte: start,
            end_byte: i,
            start_line: byte_to_line(&starts, start),
            end_line: byte_to_line(&starts, i.saturating_sub(1)),
        });
    }

    tokens
}

/// Adds the code written inside a string, `{$order->label()}` or `$order->name`, after the string's
/// own token. Each piece sits between braces, so it stays one part of the surrounding expression.
fn push_interpolated_code(
    src: &str,
    start: usize,
    end: usize,
    starts: &[usize],
    tokens: &mut Vec<Token>,
) {
    let bytes = src.as_bytes();
    let mut i = start;
    while i < end {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        let (code_start, code_end, next) = if bytes[i..end].starts_with(b"{$") {
            let close = interpolation_end(bytes, i, end);
            (i + 1, close, close + 1)
        } else if bytes[i] == b'$' && bytes.get(i + 1).copied().is_some_and(is_ident_start) {
            let mut close = i + 2;
            while close < end && is_ident_cont(bytes[close]) {
                close += 1;
            }
            let member = close + 2;
            if bytes[close..end].starts_with(b"->")
                && bytes.get(member).copied().is_some_and(is_ident_start)
            {
                close = member;
                while close < end && is_ident_cont(bytes[close]) {
                    close += 1;
                }
            }
            (i, close, close)
        } else {
            i += 1;
            continue;
        };
        let brace = |text: &str, at: usize| Token {
            kind: TokKind::Punct,
            text: text.to_string(),
            start_byte: at,
            end_byte: at,
            start_line: byte_to_line(starts, at),
            end_line: byte_to_line(starts, at),
        };
        tokens.push(brace("{", code_start));
        for mut token in tokenize_php(safe_slice(src, code_start, code_end)) {
            token.start_byte += code_start;
            token.end_byte += code_start;
            token.start_line = byte_to_line(starts, token.start_byte);
            token.end_line = byte_to_line(starts, token.end_byte.saturating_sub(1));
            tokens.push(token);
        }
        tokens.push(brace("}", code_end));
        i = next;
    }
}

/// Byte of the `}` that closes the `{$` at `open`, ignoring braces inside nested strings.
fn interpolation_end(bytes: &[u8], open: usize, end: usize) -> usize {
    let mut depth = 0usize;
    let mut quote = None;
    let mut i = open;
    while i < end {
        match (quote, bytes[i]) {
            (Some(_), b'\\') => i += 1,
            (Some(q), b) if b == q => quote = None,
            (Some(_), _) => {}
            (None, b @ (b'\'' | b'"')) => quote = Some(b),
            (None, b'{') => depth += 1,
            (None, b'}') => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            (None, _) => {}
        }
        i += 1;
    }
    end
}

/// Byte just past a heredoc or nowdoc that opens at `start`, or `None` when none opens there.
/// The closing label may be indented and followed by more code on its line.
fn heredoc_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut idx = start + bytes[start..].strip_prefix(b"<<<").map(|_| 3)?;
    while bytes.get(idx).is_some_and(|b| matches!(b, b' ' | b'\t')) {
        idx += 1;
    }
    let quoted = bytes.get(idx).is_some_and(|b| matches!(b, b'\'' | b'"'));
    if quoted {
        idx += 1;
    }
    let label_start = idx;
    if !bytes.get(idx).copied().is_some_and(is_ident_start) {
        return None;
    }
    while bytes.get(idx).copied().is_some_and(is_ident_cont) {
        idx += 1;
    }
    let label = &bytes[label_start..idx];
    while idx < bytes.len() {
        if bytes[idx] != b'\n' {
            idx += 1;
            continue;
        }
        idx += 1;
        let mut line = idx;
        while bytes.get(line).is_some_and(|b| matches!(b, b' ' | b'\t')) {
            line += 1;
        }
        let end = line + label.len();
        if bytes.get(line..end) == Some(label)
            && !bytes.get(end).copied().is_some_and(is_ident_cont)
        {
            return Some(end);
        }
    }
    Some(bytes.len())
}

fn unquote_str(raw: &str) -> String {
    if raw.len() >= 2
        && ((raw.starts_with('\'') && raw.ends_with('\''))
            || (raw.starts_with('"') && raw.ends_with('"')))
    {
        safe_slice(raw, 1, raw.len() - 1).to_string()
    } else {
        raw.to_string()
    }
}

fn is_framework_namespace(fqn: &str) -> bool {
    let trimmed = fqn.trim_start_matches('\\');
    trimmed.starts_with("Illuminate\\")
        || trimmed.starts_with("Laravel\\")
        || trimmed.starts_with("Symfony\\")
}

fn parse_qualified_name(tokens: &[Token], mut idx: usize) -> (String, usize) {
    let mut name = String::new();
    while idx < tokens.len() {
        let t = &tokens[idx];
        if t.text == "\\" {
            name.push('\\');
            idx += 1;
        } else if t.kind == TokKind::Ident {
            name.push_str(&t.text);
            idx += 1;
            // `private \Closure` is a modifier and then a name: a name has no space inside.
            if tokens
                .get(idx)
                .is_some_and(|next| next.text == "\\" && next.start_byte == t.end_byte)
            {
                continue;
            }
            break;
        } else {
            break;
        }
    }
    (name, idx)
}

fn resolve_php_name(name: &str, current_ns: &str, imports: &BTreeMap<String, String>) -> String {
    if name.is_empty() {
        return String::new();
    }
    if let Some(stripped) = name.strip_prefix('\\') {
        return stripped.to_string();
    }
    let mut parts = name.splitn(2, '\\');
    let first = parts.next().unwrap_or("");
    let rest = parts.next();
    if let Some(imported) = imports.get(first) {
        return match rest {
            Some(r) => format!("{imported}\\{r}"),
            None => imported.clone(),
        };
    }
    if current_ns.is_empty() {
        name.to_string()
    } else {
        format!("{current_ns}\\{name}")
    }
}

fn find_matching_delim(tokens: &[Token], open_idx: usize, open: &str, close: &str) -> usize {
    let mut depth = 0usize;
    for (idx, tok) in tokens.iter().enumerate().skip(open_idx) {
        if tok.text == open {
            depth += 1;
        } else if tok.text == close {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return idx;
            }
        }
    }
    tokens.len().saturating_sub(1)
}

fn classify_php_type(
    decl_kind: &str,
    fqn: &str,
    extends: Option<&str>,
    implements: &[String],
    file_path: &str,
) -> String {
    if decl_kind != "class" {
        return decl_kind.to_string();
    }
    let ext_short = extends.and_then(|e| e.rsplit('\\').next()).unwrap_or("");
    if file_path.starts_with("tests/") || ext_short.ends_with("TestCase") || fqn.ends_with("Test") {
        return "test".to_string();
    }
    if ext_short == "Controller" || fqn.contains("\\Controllers\\") || fqn.ends_with("Controller") {
        return "controller".to_string();
    }
    if ext_short == "Model" || fqn.contains("\\Models\\") {
        return "model".to_string();
    }
    if ext_short == "ServiceProvider"
        || fqn.contains("\\Providers\\")
        || fqn.ends_with("ServiceProvider")
    {
        return "provider".to_string();
    }
    if fqn.contains("\\Events\\") {
        return "event".to_string();
    }
    if fqn.contains("\\Jobs\\") || implements.iter().any(|i| i.ends_with("ShouldQueue")) {
        return "job".to_string();
    }
    "class".to_string()
}

fn is_blade(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".blade.php")
}

/// The part of a file that is only PHP. A Blade file has one when it opens with a PHP block, as
/// single-file Livewire components do. The rest of a Blade file is markup and scripts.
fn php_part<'a>(path: &str, source: &'a str) -> &'a str {
    if !is_blade(path) {
        return source;
    }
    if source.trim_start().starts_with("<?php") {
        source.find("?>").map_or(source, |end| &source[..end])
    } else {
        ""
    }
}

fn extract_php_file(file_path: &str, src: &str) -> FileExtraction {
    let mut out = FileExtraction::default();
    let starts = line_starts(src);
    let tokens = tokenize_php(src);
    let file_key = format!("file:{file_path}");

    let mut current_ns = String::new();
    let mut imports: BTreeMap<String, String> = BTreeMap::new();
    let mut i = 0usize;

    while i < tokens.len() {
        let tok = &tokens[i];
        // namespace Foo\Bar;
        if tok.kind == TokKind::Ident && tok.text == "namespace" {
            let (ns_name, next_i) = parse_qualified_name(&tokens, i + 1);
            current_ns = ns_name.trim_start_matches('\\').to_string();
            i = next_i;
            continue;
        }
        // top-level use Foo\Bar [as Alias]; or use Foo\Bar\{A, B as C};
        if tok.kind == TokKind::Ident && tok.text == "use" {
            let mut j = i + 1;
            if j < tokens.len()
                && tokens[j].kind == TokKind::Ident
                && matches!(tokens[j].text.as_str(), "function" | "const")
            {
                j += 1;
            }
            let (base_name, after_base) = parse_qualified_name(&tokens, j);
            let base_clean = base_name.trim_start_matches('\\').to_string();
            j = after_base;
            if j < tokens.len() && tokens[j].text == "{" {
                let close = find_matching_delim(&tokens, j, "{", "}");
                let mut k = j + 1;
                while k < close {
                    let (sub, next_k) = parse_qualified_name(&tokens, k);
                    k = next_k;
                    if !sub.is_empty() {
                        let fqn = if base_clean.ends_with('\\') {
                            format!("{base_clean}{sub}")
                        } else {
                            format!("{base_clean}\\{sub}")
                        };
                        let mut alias = fqn.rsplit('\\').next().unwrap_or(&fqn).to_string();
                        if k + 1 < close
                            && tokens[k].text == "as"
                            && tokens[k + 1].kind == TokKind::Ident
                        {
                            alias = tokens[k + 1].text.clone();
                            k += 2;
                        }
                        record_php_import(
                            &mut out,
                            &file_key,
                            file_path,
                            &fqn,
                            &alias,
                            SourceSpan {
                                start_line: tok.start_line,
                                end_line: tokens[close].end_line,
                                start_byte: tok.start_byte,
                                end_byte: tokens[close].end_byte,
                            },
                            &mut imports,
                        );
                    }
                    if (k < close && tokens[k].text == ",") || k == next_k {
                        k += 1;
                    }
                }
                i = close + 1;
                continue;
            } else if !base_clean.is_empty() {
                let mut alias = base_clean
                    .rsplit('\\')
                    .next()
                    .unwrap_or(&base_clean)
                    .to_string();
                let mut end_tok = tokens[j.saturating_sub(1)].clone();
                if j + 1 < tokens.len()
                    && tokens[j].text == "as"
                    && tokens[j + 1].kind == TokKind::Ident
                {
                    alias = tokens[j + 1].text.clone();
                    end_tok = tokens[j + 1].clone();
                    j += 2;
                }
                record_php_import(
                    &mut out,
                    &file_key,
                    file_path,
                    &base_clean,
                    &alias,
                    SourceSpan {
                        start_line: tok.start_line,
                        end_line: end_tok.end_line,
                        start_byte: tok.start_byte,
                        end_byte: end_tok.end_byte,
                    },
                    &mut imports,
                );
                i = j;
                continue;
            }
        }

        // class / interface / trait / enum declarations
        if tok.kind == TokKind::Ident
            && matches!(tok.text.as_str(), "class" | "interface" | "trait" | "enum")
            && !(i > 0 && tokens[i - 1].text == "::")
            && i + 1 < tokens.len()
            && tokens[i + 1].kind == TokKind::Ident
        {
            let decl_kind = tok.text.as_str();
            // `return new class extends Migration` has no name, so its place in the file names it.
            let anonymous = matches!(tokens[i + 1].text.as_str(), "extends" | "implements");
            let short_name = if anonymous {
                format!("anonymous@{file_path}:{}", tok.start_line)
            } else {
                tokens[i + 1].text.clone()
            };
            let fqn = if current_ns.is_empty() || anonymous {
                short_name.clone()
            } else {
                format!("{current_ns}\\{short_name}")
            };

            let mut j = if anonymous { i + 1 } else { i + 2 };
            let mut extends: Option<String> = None;
            let mut more_parents: Vec<String> = Vec::new();
            let mut implements: Vec<String> = Vec::new();
            while j < tokens.len() && tokens[j].text != "{" {
                if tokens[j].kind == TokKind::Ident && tokens[j].text == "extends" {
                    let (ext_raw, next_j) = parse_qualified_name(&tokens, j + 1);
                    if !ext_raw.is_empty() {
                        extends = Some(resolve_php_name(&ext_raw, &current_ns, &imports));
                    }
                    j = next_j;
                    // An interface can extend several others.
                    while j < tokens.len() && tokens[j].text == "," {
                        let (parent, next_j) = parse_qualified_name(&tokens, j + 1);
                        if !parent.is_empty() {
                            more_parents.push(resolve_php_name(&parent, &current_ns, &imports));
                        }
                        j = next_j;
                    }
                    continue;
                }
                if tokens[j].kind == TokKind::Ident && tokens[j].text == "implements" {
                    j += 1;
                    while j < tokens.len() && tokens[j].text != "{" {
                        let (imp_raw, next_j) = parse_qualified_name(&tokens, j);
                        if !imp_raw.is_empty() {
                            implements.push(resolve_php_name(&imp_raw, &current_ns, &imports));
                        }
                        j = next_j;
                        if j < tokens.len() && tokens[j].text == "," {
                            j += 1;
                        } else {
                            break;
                        }
                    }
                    continue;
                }
                j += 1;
            }
            if j < tokens.len() && tokens[j].text == "{" {
                let close = find_matching_delim(&tokens, j, "{", "}");
                let start_line = tok.start_line;
                let end_line = tokens[close].end_line;
                let (snippet, start_byte, end_byte) =
                    slice_lines(src, &starts, start_line, end_line);
                let span = SourceSpan {
                    start_line,
                    end_line,
                    start_byte,
                    end_byte,
                };
                let role_kind =
                    classify_php_type(decl_kind, &fqn, extends.as_deref(), &implements, file_path);

                let mut meta = BTreeMap::new();
                meta.insert("declaration_kind".to_string(), json!(decl_kind));
                meta.insert("namespace_php".to_string(), json!(current_ns));
                if let Some(ref ext) = extends {
                    meta.insert("extends".to_string(), json!(ext));
                }
                if !implements.is_empty() {
                    meta.insert("implements".to_string(), json!(implements));
                }

                out.symbols.push(ExtractedSymbol {
                    kind: role_kind.clone(),
                    key: fqn.clone(),
                    label: short_name.clone(),
                    file_path: file_path.to_string(),
                    span,
                    content: snippet,
                    parent_key: Some(file_key.clone()),
                    metadata: meta,
                });

                out.refs.push(ExtractedRef {
                    from_key: file_key.clone(),
                    relation: "declares".to_string(),
                    target_key: fqn.clone(),
                    resolution: ResolutionKind::Static,
                    reason: None,
                    file_path: file_path.to_string(),
                    span,
                });

                for ext in extends.iter().chain(&more_parents) {
                    out.refs.push(ExtractedRef {
                        from_key: fqn.clone(),
                        relation: "extends".to_string(),
                        target_key: ext.clone(),
                        resolution: ResolutionKind::Static,
                        reason: None,
                        file_path: file_path.to_string(),
                        span,
                    });
                    if is_framework_namespace(ext) {
                        out.refs.push(ExtractedRef {
                            from_key: fqn.clone(),
                            relation: "uses_framework_seam".to_string(),
                            target_key: ext.clone(),
                            resolution: ResolutionKind::Static,
                            reason: Some("extends_framework_type".to_string()),
                            file_path: file_path.to_string(),
                            span,
                        });
                    }
                }
                for imp in &implements {
                    out.refs.push(ExtractedRef {
                        from_key: fqn.clone(),
                        relation: "implements".to_string(),
                        target_key: imp.clone(),
                        resolution: ResolutionKind::Static,
                        reason: None,
                        file_path: file_path.to_string(),
                        span,
                    });
                    if is_framework_namespace(imp) {
                        out.refs.push(ExtractedRef {
                            from_key: fqn.clone(),
                            relation: "uses_framework_seam".to_string(),
                            target_key: imp.clone(),
                            resolution: ResolutionKind::Static,
                            reason: Some("implements_framework_contract".to_string()),
                            file_path: file_path.to_string(),
                            span,
                        });
                    }
                }

                out.classes.push(PhpClass {
                    fqn: fqn.clone(),
                    declaration: decl_kind.to_string(),
                    extends: extends.clone(),
                    start: j + 1,
                    end: close,
                });

                // Scan class body for trait uses, methods, bindings, calls, and assertions.
                extract_php_class_body(
                    file_path,
                    src,
                    &starts,
                    &tokens,
                    j + 1,
                    close,
                    &fqn,
                    &role_kind,
                    &current_ns,
                    &imports,
                    &mut out,
                );

                i = close + 1;
                continue;
            }
        }

        // Top-level function foo(...) { ... }
        if tok.kind == TokKind::Ident
            && tok.text == "function"
            && i + 1 < tokens.len()
            && tokens[i + 1].kind == TokKind::Ident
        {
            let fn_name = tokens[i + 1].text.clone();
            let fqn = if current_ns.is_empty() {
                fn_name.clone()
            } else {
                format!("{current_ns}\\{fn_name}")
            };
            let mut j = i + 2;
            while j < tokens.len() && tokens[j].text != "{" && tokens[j].text != ";" {
                j += 1;
            }
            if j < tokens.len() && tokens[j].text == "{" {
                let close = find_matching_delim(&tokens, j, "{", "}");
                let (snippet, start_byte, end_byte) =
                    slice_lines(src, &starts, tok.start_line, tokens[close].end_line);
                let span = SourceSpan {
                    start_line: tok.start_line,
                    end_line: tokens[close].end_line,
                    start_byte,
                    end_byte,
                };
                out.symbols.push(ExtractedSymbol {
                    kind: "function".to_string(),
                    key: fqn.clone(),
                    label: fn_name,
                    file_path: file_path.to_string(),
                    span,
                    content: snippet,
                    parent_key: Some(file_key.clone()),
                    metadata: BTreeMap::new(),
                });
                out.refs.push(ExtractedRef {
                    from_key: file_key.clone(),
                    relation: "declares".to_string(),
                    target_key: fqn.clone(),
                    resolution: ResolutionKind::Static,
                    reason: None,
                    file_path: file_path.to_string(),
                    span,
                });
                extract_php_body_expressions(
                    file_path,
                    &tokens,
                    i,
                    j + 1,
                    close,
                    &fqn,
                    None,
                    false,
                    &current_ns,
                    &imports,
                    &BTreeMap::new(),
                    &mut out,
                );
                i = close + 1;
                continue;
            }
        }

        // Laravel Route::get/post/put/patch/delete/any/resource(...)
        if tok.kind == TokKind::Ident
            && tok.text == "Route"
            && i + 3 < tokens.len()
            && tokens[i + 1].text == "::"
            && tokens[i + 2].kind == TokKind::Ident
            && tokens[i + 3].text == "("
        {
            let verb = tokens[i + 2].text.to_ascii_lowercase();
            if matches!(
                verb.as_str(),
                "get"
                    | "post"
                    | "put"
                    | "patch"
                    | "delete"
                    | "options"
                    | "any"
                    | "match"
                    | "resource"
                    | "apiresource"
            ) {
                let close = find_matching_delim(&tokens, i + 3, "(", ")");
                extract_laravel_route(
                    file_path,
                    src,
                    &starts,
                    &tokens,
                    i,
                    close,
                    &verb,
                    &file_key,
                    &current_ns,
                    &imports,
                    &mut out,
                );
                i = close + 1;
                continue;
            }
        }

        // Pest tests: test('...', fn/function) or it('...', fn/function)
        if tok.kind == TokKind::Ident
            && matches!(tok.text.as_str(), "test" | "it")
            && i + 2 < tokens.len()
            && tokens[i + 1].text == "("
            && tokens[i + 2].kind == TokKind::Str
        {
            let close = find_matching_delim(&tokens, i + 1, "(", ")");
            let test_title = unquote_str(&tokens[i + 2].text);
            let test_key = format!("test:{file_path}:{test_title}");
            let (snippet, start_byte, end_byte) =
                slice_lines(src, &starts, tok.start_line, tokens[close].end_line);
            let span = SourceSpan {
                start_line: tok.start_line,
                end_line: tokens[close].end_line,
                start_byte,
                end_byte,
            };
            let mut meta = BTreeMap::new();
            meta.insert("test_framework".to_string(), json!("pest"));
            out.symbols.push(ExtractedSymbol {
                kind: "test".to_string(),
                key: test_key.clone(),
                label: test_title,
                file_path: file_path.to_string(),
                span,
                content: snippet,
                parent_key: Some(file_key.clone()),
                metadata: meta,
            });
            out.refs.push(ExtractedRef {
                from_key: file_key.clone(),
                relation: "declares".to_string(),
                target_key: test_key.clone(),
                resolution: ResolutionKind::Static,
                reason: None,
                file_path: file_path.to_string(),
                span,
            });
            extract_php_body_expressions(
                file_path,
                &tokens,
                i + 2,
                i + 2,
                close,
                &test_key,
                None,
                true,
                &current_ns,
                &imports,
                &BTreeMap::new(),
                &mut out,
            );
            i = close + 1;
            continue;
        }

        i += 1;
    }

    out.namespace = current_ns;
    out.imports = imports;
    out
}

#[allow(clippy::too_many_arguments)]
fn record_php_import(
    out: &mut FileExtraction,
    file_key: &str,
    file_path: &str,
    fqn: &str,
    alias: &str,
    span: SourceSpan,
    imports: &mut BTreeMap<String, String>,
) {
    imports.insert(alias.to_string(), fqn.to_string());
    out.refs.push(ExtractedRef {
        from_key: file_key.to_string(),
        relation: "imports".to_string(),
        target_key: fqn.to_string(),
        resolution: ResolutionKind::Static,
        reason: None,
        file_path: file_path.to_string(),
        span,
    });
    if is_framework_namespace(fqn) {
        out.refs.push(ExtractedRef {
            from_key: file_key.to_string(),
            relation: "uses_framework_seam".to_string(),
            target_key: fqn.to_string(),
            resolution: ResolutionKind::Static,
            reason: Some("framework_import".to_string()),
            file_path: file_path.to_string(),
            span,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn extract_php_class_body(
    file_path: &str,
    src: &str,
    starts: &[usize],
    tokens: &[Token],
    body_start: usize,
    body_end: usize,
    class_fqn: &str,
    class_role: &str,
    current_ns: &str,
    imports: &BTreeMap<String, String>,
    out: &mut FileExtraction,
) {
    let properties = php_property_types(
        tokens,
        body_start,
        body_end,
        PhpScope {
            class_fqn: Some(class_fqn),
            current_ns,
            imports,
        },
    );
    let mut i = body_start;
    let mut depth = 0usize;
    let mut next_is_test_attr = false;

    while i < body_end {
        let tok = &tokens[i];
        if tok.text == "{" {
            depth += 1;
            i += 1;
            continue;
        }
        if tok.text == "}" {
            depth = depth.saturating_sub(1);
            i += 1;
            continue;
        }
        if depth > 0 {
            i += 1;
            continue;
        }

        // PHP 8 #[Test] attribute
        if tok.text == "#[" && i + 1 < body_end && tokens[i + 1].text == "Test" {
            next_is_test_attr = true;
            i += 2;
            continue;
        }

        // Trait use inside class body: use SomeTrait, OtherTrait;
        if tok.kind == TokKind::Ident && tok.text == "use" {
            let mut j = i + 1;
            while j < body_end && tokens[j].text != ";" && tokens[j].text != "{" {
                let (tr_raw, next_j) = parse_qualified_name(tokens, j);
                if !tr_raw.is_empty() {
                    let tr_fqn = resolve_php_name(&tr_raw, current_ns, imports);
                    out.refs.push(ExtractedRef {
                        from_key: class_fqn.to_string(),
                        relation: "uses_trait".to_string(),
                        target_key: tr_fqn,
                        resolution: ResolutionKind::Static,
                        reason: None,
                        file_path: file_path.to_string(),
                        span: SourceSpan {
                            start_line: tok.start_line,
                            end_line: tokens[next_j.saturating_sub(1)].end_line,
                            start_byte: tok.start_byte,
                            end_byte: tokens[next_j.saturating_sub(1)].end_byte,
                        },
                    });
                }
                j = next_j;
                if j < body_end && tokens[j].text == "," {
                    j += 1;
                } else {
                    break;
                }
            }
            i = j + 1;
            continue;
        }

        // Method declaration: function name(...) { ... } or abstract/interface method;
        // `function &name()` returns a reference.
        let name_idx = i + 1 + usize::from(tokens.get(i + 1).is_some_and(|t| t.text == "&"));
        if tok.kind == TokKind::Ident
            && tok.text == "function"
            && name_idx < body_end
            && tokens[name_idx].kind == TokKind::Ident
        {
            let method_name = tokens[name_idx].text.clone();
            let method_key = format!("{class_fqn}::{method_name}");
            let is_test =
                class_role == "test" && (method_name.starts_with("test") || next_is_test_attr);
            next_is_test_attr = false;

            let mut j = name_idx + 1;
            while j < body_end && tokens[j].text != "{" && tokens[j].text != ";" {
                j += 1;
            }
            if j < body_end && tokens[j].text == "{" {
                let close = find_matching_delim(tokens, j, "{", "}");
                let (snippet, start_byte, end_byte) =
                    slice_lines(src, starts, tok.start_line, tokens[close].end_line);
                let span = SourceSpan {
                    start_line: tok.start_line,
                    end_line: tokens[close].end_line,
                    start_byte,
                    end_byte,
                };
                let kind = if is_test { "test" } else { "method" };
                let mut meta = BTreeMap::new();
                meta.insert("owner".to_string(), json!(class_fqn));
                if is_test {
                    meta.insert("test_framework".to_string(), json!("phpunit"));
                }
                out.symbols.push(ExtractedSymbol {
                    kind: kind.to_string(),
                    key: method_key.clone(),
                    label: format!("{class_fqn}::{method_name}"),
                    file_path: file_path.to_string(),
                    span,
                    content: snippet,
                    parent_key: Some(class_fqn.to_string()),
                    metadata: meta,
                });
                out.refs.push(ExtractedRef {
                    from_key: class_fqn.to_string(),
                    relation: "declares".to_string(),
                    target_key: method_key.clone(),
                    resolution: ResolutionKind::Static,
                    reason: None,
                    file_path: file_path.to_string(),
                    span,
                });
                extract_php_body_expressions(
                    file_path,
                    tokens,
                    i,
                    j + 1,
                    close,
                    &method_key,
                    Some(class_fqn),
                    is_test,
                    current_ns,
                    imports,
                    &properties,
                    out,
                );
                i = close + 1;
                continue;
            } else if j < body_end && tokens[j].text == ";" {
                let (snippet, start_byte, end_byte) =
                    slice_lines(src, starts, tok.start_line, tokens[j].end_line);
                let span = SourceSpan {
                    start_line: tok.start_line,
                    end_line: tokens[j].end_line,
                    start_byte,
                    end_byte,
                };
                out.symbols.push(ExtractedSymbol {
                    kind: "method".to_string(),
                    key: method_key.clone(),
                    label: format!("{class_fqn}::{method_name}"),
                    file_path: file_path.to_string(),
                    span,
                    content: snippet,
                    parent_key: Some(class_fqn.to_string()),
                    metadata: BTreeMap::new(),
                });
                out.refs.push(ExtractedRef {
                    from_key: class_fqn.to_string(),
                    relation: "declares".to_string(),
                    target_key: method_key,
                    resolution: ResolutionKind::Static,
                    reason: None,
                    file_path: file_path.to_string(),
                    span,
                });
                i = j + 1;
                continue;
            }
        }

        i += 1;
    }
}

#[allow(clippy::too_many_arguments)]
fn extract_laravel_route(
    file_path: &str,
    src: &str,
    starts: &[usize],
    tokens: &[Token],
    start_idx: usize,
    close_idx: usize,
    verb: &str,
    file_key: &str,
    current_ns: &str,
    imports: &BTreeMap<String, String>,
    out: &mut FileExtraction,
) {
    let start_tok = &tokens[start_idx];
    let end_tok = &tokens[close_idx];
    let (snippet, start_byte, end_byte) =
        slice_lines(src, starts, start_tok.start_line, end_tok.end_line);
    let span = SourceSpan {
        start_line: start_tok.start_line,
        end_line: end_tok.end_line,
        start_byte,
        end_byte,
    };

    // The first argument is the address, except in `match`, which lists its verbs first.
    let uri = laravel::literal_argument(tokens, start_idx + 3, usize::from(verb == "match"))
        .unwrap_or_else(|| format!("<dynamic@L{}>", start_tok.start_line));

    let route_key = format!(
        "route:{}:{}:L{}",
        verb.to_ascii_uppercase(),
        uri,
        start_tok.start_line
    );
    let mut meta = BTreeMap::new();
    meta.insert("http_verb".to_string(), json!(verb.to_ascii_uppercase()));
    meta.insert("uri".to_string(), json!(uri));

    out.symbols.push(ExtractedSymbol {
        kind: "route".to_string(),
        key: route_key.clone(),
        label: format!("{} {}", verb.to_ascii_uppercase(), uri),
        file_path: file_path.to_string(),
        span,
        content: snippet,
        parent_key: Some(file_key.to_string()),
        metadata: meta,
    });
    out.refs.push(ExtractedRef {
        from_key: file_key.to_string(),
        relation: "declares".to_string(),
        target_key: route_key.clone(),
        resolution: ResolutionKind::Static,
        reason: None,
        file_path: file_path.to_string(),
        span,
    });

    // The handler is [Controller::class, 'method'] or Controller::class.
    let scope = PhpScope {
        class_fqn: None,
        current_ns,
        imports,
    };
    let resolved_target = laravel::route_handler(
        tokens,
        start_idx + 3,
        usize::from(verb == "match") + 1,
        &laravel::RouteGroup::default(),
        scope,
    );

    if let Some(target) = resolved_target {
        out.refs.push(ExtractedRef {
            from_key: route_key,
            relation: "routes_to".to_string(),
            target_key: target,
            resolution: ResolutionKind::Static,
            reason: None,
            file_path: file_path.to_string(),
            span,
        });
    } else {
        out.refs.push(ExtractedRef {
            from_key: route_key.clone(),
            relation: "unresolved_route".to_string(),
            target_key: format!("unresolved:route:{route_key}"),
            resolution: ResolutionKind::Unresolved,
            reason: Some("dynamic_or_closure_route_action".to_string()),
            file_path: file_path.to_string(),
            span,
        });
    }
}

/// Class names a body can call methods on, taken only from declarations: typed properties,
/// promoted constructor parameters, typed parameters, and direct `new` or container lookups.
#[derive(Debug, Default)]
struct ReceiverTypes {
    properties: BTreeMap<String, String>,
    /// `None` marks a variable whose class is unknown or differs between assignments.
    variables: BTreeMap<String, Option<String>>,
}

impl ReceiverTypes {
    fn observe(&mut self, variable: &str, class: Option<String>) {
        self.variables
            .entry(variable.to_string())
            .and_modify(|known| {
                if *known != class {
                    *known = None;
                }
            })
            .or_insert(class);
    }
}

/// The names needed to turn a PHP class name as written into a fully qualified one.
#[derive(Clone, Copy)]
struct PhpScope<'a> {
    class_fqn: Option<&'a str>,
    current_ns: &'a str,
    imports: &'a BTreeMap<String, String>,
}

impl PhpScope<'_> {
    fn resolve(&self, name: &str) -> Option<String> {
        match name.to_ascii_lowercase().as_str() {
            "self" | "static" => self.class_fqn.map(str::to_string),
            "" | "parent" | "array" | "bool" | "callable" | "false" | "float" | "int"
            | "iterable" | "mixed" | "never" | "null" | "object" | "string" | "true" | "void" => {
                None
            }
            _ => Some(resolve_php_name(name, self.current_ns, self.imports)),
        }
    }
}

fn is_php_modifier(text: &str) -> bool {
    matches!(
        text,
        "public" | "protected" | "private" | "static" | "readonly" | "var" | "final"
    )
}

/// Index just past an attribute group such as `#[Locked]`.
fn skip_php_attribute(tokens: &[Token], open_idx: usize, end: usize) -> usize {
    let mut depth = 0usize;
    for (idx, tok) in tokens.iter().enumerate().take(end).skip(open_idx) {
        match tok.text.as_str() {
            "[" | "#[" => depth += 1,
            "]" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return idx + 1;
                }
            }
            _ => {}
        }
    }
    end
}

/// Reads one declared class from the tokens before a property or parameter name.
/// Unions, intersections, scalars, and variadics name no single class, so they return `None`.
fn declared_php_class(declaration: &[Token], scope: PhpScope<'_>) -> Option<String> {
    let mut names = Vec::new();
    let mut idx = 0usize;
    while idx < declaration.len() {
        let text = declaration[idx].text.as_str();
        if text == "." {
            return None;
        }
        // `private(set)` limits who may write the property; it is not part of the type.
        if text == "(" && idx > 0 && is_php_modifier(&declaration[idx - 1].text) {
            idx = find_matching_delim(declaration, idx, "(", ")") + 1;
            continue;
        }
        let (name, next) = parse_qualified_name(declaration, idx);
        if name.is_empty() {
            idx += 1;
            continue;
        }
        if !is_php_modifier(&name) && !name.eq_ignore_ascii_case("null") {
            names.push(name);
        }
        idx = next;
    }
    match names.as_slice() {
        [name] => scope.resolve(name),
        _ => None,
    }
}

struct PhpParameter {
    name: String,
    class: Option<String>,
    promoted: bool,
}

fn php_parameters(tokens: &[Token], open_idx: usize, scope: PhpScope<'_>) -> Vec<PhpParameter> {
    let close = find_matching_delim(tokens, open_idx, "(", ")");
    let mut parameters = Vec::new();
    let mut start = open_idx + 1;
    let mut idx = start;
    let mut named = false;
    while idx < close {
        let tok = &tokens[idx];
        match tok.text.as_str() {
            "#[" => {
                idx = skip_php_attribute(tokens, idx, close);
                if !named {
                    start = idx;
                }
                continue;
            }
            "(" => {
                idx = find_matching_delim(tokens, idx, "(", ")") + 1;
                continue;
            }
            "[" => {
                idx = find_matching_delim(tokens, idx, "[", "]") + 1;
                continue;
            }
            "," => {
                start = idx + 1;
                named = false;
            }
            _ if tok.kind == TokKind::Var && !named => {
                let declaration = &tokens[start..idx];
                parameters.push(PhpParameter {
                    name: tok.text.clone(),
                    class: declared_php_class(declaration, scope),
                    promoted: declaration.iter().any(|t| is_php_modifier(&t.text)),
                });
                named = true;
            }
            _ => {}
        }
        idx += 1;
    }
    parameters
}

/// Collects the declared class of every property, including promoted constructor parameters.
fn php_property_types(
    tokens: &[Token],
    body_start: usize,
    body_end: usize,
    scope: PhpScope<'_>,
) -> BTreeMap<String, String> {
    let mut properties = BTreeMap::new();
    let mut start = body_start;
    let mut idx = body_start;
    let mut named = false;
    while idx < body_end {
        let tok = &tokens[idx];
        match tok.text.as_str() {
            "#[" => {
                idx = skip_php_attribute(tokens, idx, body_end);
                if !named {
                    start = idx;
                }
                continue;
            }
            "{" => {
                idx = find_matching_delim(tokens, idx, "{", "}") + 1;
                start = idx;
                named = false;
                continue;
            }
            ";" => {
                start = idx + 1;
                named = false;
            }
            "function" => {
                let Some(open) = (idx + 1..body_end.min(idx + 4)).find(|&k| tokens[k].text == "(")
                else {
                    idx += 1;
                    continue;
                };
                if tokens[open - 1].text.eq_ignore_ascii_case("__construct") {
                    for parameter in php_parameters(tokens, open, scope) {
                        if parameter.promoted
                            && let Some(class) = parameter.class
                        {
                            properties
                                .insert(parameter.name.trim_start_matches('$').to_string(), class);
                        }
                    }
                }
                idx = find_matching_delim(tokens, open, "(", ")") + 1;
                continue;
            }
            _ if tok.kind == TokKind::Var && !named => {
                if let Some(class) = declared_php_class(&tokens[start..idx], scope) {
                    properties.insert(tok.text.trim_start_matches('$').to_string(), class);
                }
                named = true;
            }
            _ => {}
        }
        idx += 1;
    }
    properties
}

/// Collects the class of each local variable between `start` and `end`. Closures share the map,
/// so a name used for two different classes is unknown rather than guessed.
fn collect_php_variable_types(
    tokens: &[Token],
    start: usize,
    end: usize,
    scope: PhpScope<'_>,
    types: &mut ReceiverTypes,
) {
    let mut parameters_end = start;
    for idx in start..end {
        let tok = &tokens[idx];
        // `->as(...)` and `Route::as(...)` name members, not keywords.
        if idx > start && matches!(tokens[idx - 1].text.as_str(), "->" | "::") {
            continue;
        }
        if matches!(tok.text.as_str(), "function" | "fn")
            && let Some(open) = (idx + 1..end.min(idx + 4)).find(|&k| tokens[k].text == "(")
        {
            parameters_end = find_matching_delim(tokens, open, "(", ")");
            for parameter in php_parameters(tokens, open, scope) {
                types.observe(&parameter.name, parameter.class);
            }
        }
        // catch (SomeException $e)
        if tok.text == "catch" && idx + 1 < end && tokens[idx + 1].text == "(" {
            for parameter in php_parameters(tokens, idx + 1, scope) {
                types.observe(&parameter.name, parameter.class);
            }
        }
        // foreach (... as $key => $value)
        if tok.text == "as" {
            for target in tokens[idx + 1..end].iter().take_while(|t| t.text != ")") {
                if target.kind == TokKind::Var {
                    types.observe(&target.text, None);
                }
            }
        }
        // global $a, $b;
        if tok.text == "global" {
            for target in tokens[idx + 1..end].iter().take_while(|t| t.text != ";") {
                if target.kind == TokKind::Var {
                    types.observe(&target.text, None);
                }
            }
        }
        // [$a, $b] = ... and [$a, $b] in foreach are covered here and above.
        if tok.text == "[" {
            let close = find_matching_delim(tokens, idx, "[", "]");
            if is_php_assignment(tokens, close + 1, end) {
                for target in &tokens[idx + 1..close] {
                    if target.kind == TokKind::Var {
                        types.observe(&target.text, None);
                    }
                }
            }
        }
        if tok.kind != TokKind::Var {
            continue;
        }
        // `?Order $order = null` states a default, and the declared class still holds.
        if idx < parameters_end {
            continue;
        }
        if is_php_assignment(tokens, idx + 1, end) {
            let value_start = idx + 2;
            let value_end = php_expression_end(tokens, value_start, end);
            // Properties are known by now; other variables are not, so `$a = $b` stays unknown.
            let class = if value_end == value_start + 1 {
                None
            } else {
                php_expression_class(tokens, value_start, value_end, scope, types)
            };
            types.observe(&tok.text, class);
        } else if idx + 3 < end
            && tokens[idx + 1].text == "?"
            && tokens[idx + 2].text == "?"
            && tokens[idx + 3].text == "="
        {
            types.observe(&tok.text, None);
        }
    }
}

/// True for `=`, and false for `==` and `===`, which the tokenizer splits into single characters.
fn is_php_assignment(tokens: &[Token], idx: usize, end: usize) -> bool {
    idx + 1 < end && tokens[idx].text == "=" && tokens[idx + 1].text != "="
}

/// Index of the token that ends the expression starting at `start`.
fn php_expression_end(tokens: &[Token], start: usize, end: usize) -> usize {
    let mut idx = start;
    while idx < end {
        idx = match tokens[idx].text.as_str() {
            "(" => find_matching_delim(tokens, idx, "(", ")") + 1,
            "[" => find_matching_delim(tokens, idx, "[", "]") + 1,
            "{" => find_matching_delim(tokens, idx, "{", "}") + 1,
            ";" | "," | ")" | "]" | "}" => return idx,
            _ => idx + 1,
        };
    }
    end
}

/// Reads `Foo::class` as the first argument of the call opened at `open_idx`.
fn php_class_argument(tokens: &[Token], open_idx: usize, scope: PhpScope<'_>) -> Option<String> {
    let (name, next) = parse_qualified_name(tokens, open_idx + 1);
    let is_class_constant = tokens.get(next).is_some_and(|t| t.text == "::")
        && tokens.get(next + 1).is_some_and(|t| t.text == "class")
        && tokens
            .get(next + 2)
            .is_some_and(|t| matches!(t.text.as_str(), ")" | ","));
    if is_class_constant {
        scope.resolve(&name)
    } else {
        None
    }
}

/// The class of the expression in `start..end`, when a declaration states it.
fn php_expression_class(
    tokens: &[Token],
    start: usize,
    end: usize,
    scope: PhpScope<'_>,
    types: &ReceiverTypes,
) -> Option<String> {
    let first = tokens.get(start).filter(|_| start < end)?;

    if first.kind == TokKind::Var {
        if end == start + 1 {
            return if first.text == "$this" {
                scope.class_fqn.map(str::to_string)
            } else {
                types.variables.get(&first.text).cloned().flatten()
            };
        }
        // $this->property
        if first.text == "$this"
            && end == start + 3
            && tokens[start + 1].text == "->"
            && tokens[start + 2].kind == TokKind::Ident
        {
            return types.properties.get(&tokens[start + 2].text).cloned();
        }
    }

    // (new Foo(...))
    if first.text == "(" && find_matching_delim(tokens, start, "(", ")") + 1 == end {
        return php_expression_class(tokens, start + 1, end - 1, scope, types);
    }

    // new Foo or new Foo(...)
    if first.text == "new" {
        let (name, next) = parse_qualified_name(tokens, start + 1);
        let ends_here = next == end
            || (tokens[next].text == "(" && find_matching_delim(tokens, next, "(", ")") + 1 == end);
        return if ends_here && name != "class" {
            scope.resolve(&name)
        } else {
            None
        };
    }

    // app(Foo::class), resolve(Foo::class), app()->make(Foo::class),
    // $this->app->make(Foo::class), and App::make(Foo::class)
    let texts: Vec<&str> = tokens[start..end]
        .iter()
        .take(6)
        .map(|t| t.text.as_str())
        .collect();
    let open = match texts.as_slice() {
        ["app" | "resolve", "(", second, ..] if *second != ")" => start + 1,
        ["app", "(", ")", "->", "make", "(", ..] => start + 5,
        ["$this", "->", "app", "->", "make", "(", ..] => start + 5,
        ["App", "::", "make", "(", ..]
            if matches!(
                scope.resolve("App").as_deref(),
                Some("App" | "Illuminate\\Support\\Facades\\App")
            ) =>
        {
            start + 3
        }
        _ => return None,
    };
    if find_matching_delim(tokens, open, "(", ")") + 1 == end {
        php_class_argument(tokens, open, scope)
    } else {
        None
    }
}

fn find_opening_delim(tokens: &[Token], close_idx: usize, floor: usize) -> usize {
    let (open, close) = if tokens[close_idx].text == ")" {
        ("(", ")")
    } else {
        ("[", "]")
    };
    let mut depth = 0usize;
    for idx in (floor..=close_idx).rev() {
        if tokens[idx].text == close {
            depth += 1;
        } else if tokens[idx].text == open {
            depth -= 1;
            if depth == 0 {
                return idx;
            }
        }
    }
    floor
}

/// Index where the receiver ending just before `end` starts: `$this->a` in `$this->a->b()`.
fn php_receiver_start(tokens: &[Token], end: usize, floor: usize) -> usize {
    let mut idx = end;
    while idx > floor {
        let last = &tokens[idx - 1];
        let mut start = idx - 1;
        if matches!(last.text.as_str(), ")" | "]") {
            start = find_opening_delim(tokens, idx - 1, floor);
            // `(string) (new Report)->name()`: the parentheses before are a cast, not a call.
            let after_cast = start >= floor + 3
                && tokens[start - 1].text == ")"
                && tokens[start - 3].text == "("
                && is_cast(&tokens[start - 2].text);
            let has_callee = start > floor && !after_cast && {
                let before = &tokens[start - 1];
                before.kind == TokKind::Var
                    || matches!(before.text.as_str(), ")" | "]")
                    || (before.kind == TokKind::Ident
                        && ((start > floor + 1
                            && matches!(tokens[start - 2].text.as_str(), "->" | "::"))
                            || !matches!(
                                before.text.as_str(),
                                "return"
                                    | "echo"
                                    | "print"
                                    | "yield"
                                    | "from"
                                    | "throw"
                                    | "clone"
                                    | "case"
                                    | "and"
                                    | "or"
                                    | "xor"
                                    | "else"
                                    | "do"
                                    | "instanceof"
                            )))
            };
            if has_callee {
                idx = start;
                continue;
            }
            return start;
        }
        if last.kind == TokKind::Ident {
            start = laravel::name_start(tokens, idx, floor);
            if start > floor && tokens[start - 1].text == "new" {
                return start - 1;
            }
        }
        if start > floor && matches!(tokens[start - 1].text.as_str(), "->" | "::") {
            idx = start - 1;
            if idx > floor && tokens[idx].text == "->" && tokens[idx - 1].text == "?" {
                idx -= 1;
            }
            continue;
        }
        return start;
    }
    floor
}

fn is_cast(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "array" | "bool" | "boolean" | "float" | "double" | "int" | "integer" | "object" | "string"
    )
}

fn is_binding_method(name: &str) -> bool {
    matches!(name, "bind" | "singleton" | "scoped")
}

/// True when a chain in `start..end` contains a call whose receiver class is unknown.
fn has_unread_call(
    tokens: &[Token],
    start: usize,
    end: usize,
    scope: PhpScope<'_>,
    types: &ReceiverTypes,
) -> bool {
    let mut idx = start;
    while idx < end {
        idx = match tokens[idx].text.as_str() {
            "(" => find_matching_delim(tokens, idx, "(", ")") + 1,
            "[" => find_matching_delim(tokens, idx, "[", "]") + 1,
            "{" => find_matching_delim(tokens, idx, "{", "}") + 1,
            "->" if idx + 2 < end && tokens[idx + 2].text == "(" => {
                let close = find_matching_delim(tokens, idx + 2, "(", ")") + 1;
                let receiver_end = laravel::receiver_end(tokens, idx);
                if php_expression_class(tokens, start, receiver_end, scope, types).is_none()
                    && php_expression_class(tokens, start, close, scope, types).is_none()
                {
                    return true;
                }
                close
            }
            _ => idx + 1,
        };
    }
    false
}

/// Records `$receiver->method(...)`. The edge names the declared class when there is one, and is
/// unresolved when there is not, so a missing caller can be told apart from an unread one.
#[allow(clippy::too_many_arguments)]
fn record_php_receiver_call(
    file_path: &str,
    tokens: &[Token],
    arrow_idx: usize,
    body_start: usize,
    owner_key: &str,
    is_test: bool,
    scope: PhpScope<'_>,
    types: &ReceiverTypes,
    out: &mut FileExtraction,
) {
    let method = &tokens[arrow_idx + 1];
    let receiver_end = if arrow_idx > body_start && tokens[arrow_idx - 1].text == "?" {
        arrow_idx - 1
    } else {
        arrow_idx
    };
    let receiver_start = php_receiver_start(tokens, receiver_end, body_start);
    let span = SourceSpan {
        start_line: tokens[receiver_start].start_line,
        end_line: method.end_line,
        start_byte: tokens[receiver_start].start_byte,
        end_byte: method.end_byte,
    };

    if let Some(class) = php_expression_class(tokens, receiver_start, receiver_end, scope, types) {
        out.refs.push(ExtractedRef {
            from_key: owner_key.to_string(),
            relation: if is_test { "tests" } else { "calls" }.to_string(),
            target_key: format!("{class}::{}", method.text),
            resolution: ResolutionKind::Static,
            reason: Some("declared_receiver_type".to_string()),
            file_path: file_path.to_string(),
            span,
        });
        if is_framework_namespace(&class) {
            out.refs.push(ExtractedRef {
                from_key: owner_key.to_string(),
                relation: "uses_framework_seam".to_string(),
                target_key: class,
                resolution: ResolutionKind::Static,
                reason: Some(format!("instance_call:{}", method.text)),
                file_path: file_path.to_string(),
                span,
            });
        }
        return;
    }

    // `app()->make(Foo::class)` is a lookup, and the call made on its result carries the edge.
    let call_end = find_matching_delim(tokens, arrow_idx + 2, "(", ")") + 1;
    if php_expression_class(tokens, receiver_start, call_end, scope, types).is_some() {
        return;
    }

    // Assertions inside tests describe the test itself, not a dependency.
    if is_test && (method.text.starts_with("assert") || tokens[receiver_start].text == "expect") {
        return;
    }

    // `$a->b()->c()`: an unresolved `b` already covers the rest of the chain.
    if has_unread_call(tokens, receiver_start, receiver_end, scope, types) {
        return;
    }
    let reason = if tokens[receiver_end - 1].text == ")" {
        "call_result_receiver"
    } else {
        "untyped_receiver"
    };
    out.refs.push(ExtractedRef {
        from_key: owner_key.to_string(),
        relation: "unresolved_call".to_string(),
        target_key: format!(
            "unresolved:{reason}:{file_path}:L{}:{}",
            method.start_line, method.text
        ),
        resolution: ResolutionKind::Unresolved,
        reason: Some(reason.to_string()),
        file_path: file_path.to_string(),
        span,
    });
}

#[allow(clippy::too_many_arguments)]
fn extract_php_body_expressions(
    file_path: &str,
    tokens: &[Token],
    declared_from: usize,
    body_start: usize,
    body_end: usize,
    owner_key: &str,
    class_fqn: Option<&str>,
    is_test: bool,
    current_ns: &str,
    imports: &BTreeMap<String, String>,
    properties: &BTreeMap<String, String>,
    out: &mut FileExtraction,
) {
    let scope = PhpScope {
        class_fqn,
        current_ns,
        imports,
    };
    let mut types = ReceiverTypes {
        properties: properties.clone(),
        ..ReceiverTypes::default()
    };
    collect_php_variable_types(tokens, declared_from, body_end, scope, &mut types);

    let mut i = body_start;
    while i < body_end {
        let tok = &tokens[i];
        let tok_span = SourceSpan {
            start_line: tok.start_line,
            end_line: tok.end_line,
            start_byte: tok.start_byte,
            end_byte: tok.end_byte,
        };

        // Dynamic dispatch: $obj->$method(...)
        if tok.text == "->"
            && i + 2 < body_end
            && tokens[i + 1].kind == TokKind::Var
            && tokens[i + 2].text == "("
        {
            let var_name = &tokens[i + 1].text;
            let receiver_end = laravel::receiver_end(tokens, i);
            let receiver_start = php_receiver_start(tokens, receiver_end, body_start);
            if has_unread_call(tokens, receiver_start, receiver_end, scope, &types) {
                i += 2;
                continue;
            }
            out.refs.push(ExtractedRef {
                from_key: owner_key.to_string(),
                relation: "unresolved_call".to_string(),
                target_key: format!(
                    "unresolved:dynamic_dispatch:{file_path}:L{}:{var_name}",
                    tok.start_line
                ),
                resolution: ResolutionKind::Unresolved,
                reason: Some("dynamic_dispatch".to_string()),
                file_path: file_path.to_string(),
                span: tok_span,
            });
            i += 2;
            continue;
        }

        // Dynamic instantiation: new $class(...)
        if tok.kind == TokKind::Ident
            && tok.text == "new"
            && i + 1 < body_end
            && tokens[i + 1].kind == TokKind::Var
        {
            let var_name = &tokens[i + 1].text;
            out.refs.push(ExtractedRef {
                from_key: owner_key.to_string(),
                relation: "unresolved_call".to_string(),
                target_key: format!(
                    "unresolved:dynamic_new:{file_path}:L{}:{var_name}",
                    tok.start_line
                ),
                resolution: ResolutionKind::Unresolved,
                reason: Some("dynamic_instantiation".to_string()),
                file_path: file_path.to_string(),
                span: tok_span,
            });
            i += 2;
            // `new $this->job(...)` names a property, not a method.
            while i + 1 < body_end && tokens[i].text == "->" {
                i += 2;
            }
            continue;
        }

        // call_user_func / call_user_func_array
        if tok.kind == TokKind::Ident
            && matches!(tok.text.as_str(), "call_user_func" | "call_user_func_array")
            && i + 1 < body_end
            && tokens[i + 1].text == "("
        {
            out.refs.push(ExtractedRef {
                from_key: owner_key.to_string(),
                relation: "unresolved_call".to_string(),
                target_key: format!("unresolved:{}:{file_path}:L{}", tok.text, tok.start_line),
                resolution: ResolutionKind::Unresolved,
                reason: Some("dynamic_dispatch".to_string()),
                file_path: file_path.to_string(),
                span: tok_span,
            });
            i += 2;
            continue;
        }

        // Static instantiation: new Foo(...)
        if tok.kind == TokKind::Ident && tok.text == "new" && i + 1 < body_end {
            let (raw, next_i) = parse_qualified_name(tokens, i + 1);
            if !raw.is_empty() && raw != "self" && raw != "static" && raw != "class" {
                let target = resolve_php_name(&raw, current_ns, imports);
                let rel = if is_test { "tests" } else { "references" };
                out.refs.push(ExtractedRef {
                    from_key: owner_key.to_string(),
                    relation: rel.to_string(),
                    target_key: target.clone(),
                    resolution: ResolutionKind::Static,
                    reason: None,
                    file_path: file_path.to_string(),
                    span: tok_span,
                });
                if is_framework_namespace(&target) {
                    out.refs.push(ExtractedRef {
                        from_key: owner_key.to_string(),
                        relation: "uses_framework_seam".to_string(),
                        target_key: target,
                        resolution: ResolutionKind::Static,
                        reason: Some("instantiates_framework_type".to_string()),
                        file_path: file_path.to_string(),
                        span: tok_span,
                    });
                }
                i = next_i;
                continue;
            }
        }

        // Container binding: ->bind(Iface::class, Concrete::class) / singleton / scoped
        if tok.text == "->"
            && i + 2 < body_end
            && tokens[i + 1].kind == TokKind::Ident
            && is_binding_method(&tokens[i + 1].text)
            && tokens[i + 2].text == "("
        {
            let classes: Vec<Option<String>> = laravel::arguments(tokens, i + 2)
                .into_iter()
                .take(2)
                .map(|(start, end)| laravel::class_constant(tokens, start, end, scope))
                .collect();
            if let [Some(contract), Some(concrete)] = classes.as_slice() {
                out.refs.push(ExtractedRef {
                    from_key: owner_key.to_string(),
                    relation: "binds".to_string(),
                    target_key: contract.clone(),
                    resolution: ResolutionKind::Static,
                    reason: Some(format!("bound_to:{concrete}")),
                    file_path: file_path.to_string(),
                    span: tok_span,
                });
                out.refs.push(ExtractedRef {
                    from_key: owner_key.to_string(),
                    relation: "references".to_string(),
                    target_key: concrete.clone(),
                    resolution: ResolutionKind::Static,
                    reason: Some("binding_concrete".to_string()),
                    file_path: file_path.to_string(),
                    span: tok_span,
                });
                i = find_matching_delim(tokens, i + 2, "(", ")") + 1;
                continue;
            } else {
                out.refs.push(ExtractedRef {
                    from_key: owner_key.to_string(),
                    relation: "unresolved_binding".to_string(),
                    target_key: format!(
                        "unresolved:binding:{file_path}:L{}",
                        tokens[i + 1].start_line
                    ),
                    resolution: ResolutionKind::Unresolved,
                    reason: Some("dynamic_or_closure_binding".to_string()),
                    file_path: file_path.to_string(),
                    span: tok_span,
                });
            }
            // The factory's own code, and the call when its receiver is known, are read below.
        }

        // Static call / dispatch: Foo::bar(...)
        if tok.kind == TokKind::Ident
            && i + 3 < body_end
            && tokens[i + 1].text == "::"
            && tokens[i + 2].kind == TokKind::Ident
            && tokens[i + 3].text == "("
        {
            let start = laravel::name_start(tokens, i + 1, body_start);
            let (receiver, _) = parse_qualified_name(tokens, start);
            let method = &tokens[i + 2].text;
            let target_cls = match receiver.as_str() {
                "self" | "static" => class_fqn.map(str::to_string),
                "parent" => out
                    .refs
                    .iter()
                    .find(|r| r.relation == "extends" && Some(r.from_key.as_str()) == class_fqn)
                    .map(|r| r.target_key.clone()),
                _ => Some(resolve_php_name(&receiver, current_ns, imports)),
            };
            if let Some(cls) = target_cls {
                // `Event::dispatch(...)` calls the facade; the event it carries is a separate link.
                let is_dispatch =
                    method == "dispatch" && !cls.starts_with("Illuminate\\Support\\Facades\\");
                let target = if is_dispatch {
                    cls.clone()
                } else {
                    format!("{cls}::{method}")
                };
                let rel = if is_dispatch {
                    "dispatches"
                } else if is_test {
                    "tests"
                } else {
                    "calls"
                };
                out.refs.push(ExtractedRef {
                    from_key: owner_key.to_string(),
                    relation: rel.to_string(),
                    target_key: target,
                    resolution: ResolutionKind::Static,
                    reason: None,
                    file_path: file_path.to_string(),
                    span: tok_span,
                });
                if is_framework_namespace(&cls) {
                    out.refs.push(ExtractedRef {
                        from_key: owner_key.to_string(),
                        relation: "uses_framework_seam".to_string(),
                        target_key: cls,
                        resolution: ResolutionKind::Static,
                        reason: Some(format!("static_call:{method}")),
                        file_path: file_path.to_string(),
                        span: tok_span,
                    });
                }
            }
            i += 3;
            continue;
        }

        // $this->method(...)
        if tok.kind == TokKind::Var
            && tok.text == "$this"
            && i + 3 < body_end
            && tokens[i + 1].text == "->"
            && tokens[i + 2].kind == TokKind::Ident
            && tokens[i + 3].text == "("
            && !is_binding_method(&tokens[i + 2].text)
        {
            let method = &tokens[i + 2].text;
            if let Some(cls) = class_fqn
                && !(is_test && method.starts_with("assert"))
            {
                out.refs.push(ExtractedRef {
                    from_key: owner_key.to_string(),
                    relation: "calls".to_string(),
                    target_key: format!("{cls}::{method}"),
                    resolution: ResolutionKind::Static,
                    reason: None,
                    file_path: file_path.to_string(),
                    span: tok_span,
                });
            } else if class_fqn.is_none() {
                // A Pest closure runs inside a test case that its own file does not name.
                record_php_receiver_call(
                    file_path,
                    tokens,
                    i + 1,
                    body_start,
                    owner_key,
                    is_test,
                    scope,
                    &types,
                    out,
                );
            }
            i += 3;
            continue;
        }

        // $callable(...)
        if tok.kind == TokKind::Var
            && i + 1 < body_end
            && tokens[i + 1].text == "("
            && !(i > body_start && tokens[i - 1].text == "::")
        {
            out.refs.push(ExtractedRef {
                from_key: owner_key.to_string(),
                relation: "unresolved_call".to_string(),
                target_key: format!(
                    "unresolved:variable_function:{file_path}:L{}:{}",
                    tok.start_line, tok.text
                ),
                resolution: ResolutionKind::Unresolved,
                reason: Some("variable_function".to_string()),
                file_path: file_path.to_string(),
                span: tok_span,
            });
            i += 1;
            continue;
        }

        // $this->property->method(...), $variable->method(...), app(Foo::class)->method(...)
        if tok.text == "->"
            && i > body_start
            && i + 2 < body_end
            && tokens[i + 1].kind == TokKind::Ident
            && tokens[i + 2].text == "("
        {
            record_php_receiver_call(
                file_path, tokens, i, body_start, owner_key, is_test, scope, &types, out,
            );
            i += 2;
            continue;
        }

        // Test class references: Foo::class inside test bodies
        if is_test
            && tok.kind == TokKind::Ident
            && i + 2 < body_end
            && tokens[i + 1].text == "::"
            && tokens[i + 2].text == "class"
        {
            let start = laravel::name_start(tokens, i + 1, body_start);
            let (name, _) = parse_qualified_name(tokens, start);
            let target = resolve_php_name(&name, current_ns, imports);
            out.refs.push(ExtractedRef {
                from_key: owner_key.to_string(),
                relation: "tests".to_string(),
                target_key: target,
                resolution: ResolutionKind::Static,
                reason: Some("class_reference_in_test".to_string()),
                file_path: file_path.to_string(),
                span: tok_span,
            });
            i += 3;
            continue;
        }

        i += 1;
    }

    out.bodies.push(PhpBody {
        owner_key: owner_key.to_string(),
        class_fqn: class_fqn.map(str::to_string),
        is_test,
        declared_from,
        start: body_start,
        end: body_end,
        types,
    });
}

// ---------------------------------------------------------------------------
// Deterministic Rust structural extraction
// ---------------------------------------------------------------------------

fn extract_rust_file(file_path: &str, src: &str) -> FileExtraction {
    let mut out = FileExtraction::default();
    let starts = line_starts(src);
    let file_key = format!("file:{file_path}");
    let lines: Vec<&str> = src.lines().collect();
    let mut idx = 0usize;
    let mut next_is_test = false;

    while idx < lines.len() {
        let trimmed = lines[idx].trim();
        let line_no = idx + 1;

        if trimmed.starts_with("#[test]") || trimmed.starts_with("#[tokio::test") {
            next_is_test = true;
            idx += 1;
            continue;
        }

        // use crate::foo::bar;
        if let Some(rest) = trimmed.strip_prefix("use ") {
            let target = rest.trim_end_matches(';').trim().to_string();
            if !target.is_empty() {
                let (_, sb, eb) = slice_lines(src, &starts, line_no, line_no);
                out.refs.push(ExtractedRef {
                    from_key: file_key.clone(),
                    relation: "imports".to_string(),
                    target_key: target,
                    resolution: ResolutionKind::Static,
                    reason: None,
                    file_path: file_path.to_string(),
                    span: SourceSpan {
                        start_line: line_no,
                        end_line: line_no,
                        start_byte: sb,
                        end_byte: eb,
                    },
                });
            }
            idx += 1;
            continue;
        }

        // pub? (struct|enum|trait|fn) Name
        let without_vis = trimmed
            .strip_prefix("pub(crate) ")
            .or_else(|| trimmed.strip_prefix("pub(super) "))
            .or_else(|| trimmed.strip_prefix("pub "))
            .unwrap_or(trimmed);
        let without_async = without_vis.strip_prefix("async ").unwrap_or(without_vis);

        let matched = [
            ("struct ", "struct"),
            ("enum ", "enum"),
            ("trait ", "trait"),
            ("fn ", "function"),
        ]
        .iter()
        .find_map(|(prefix, kind)| without_async.strip_prefix(prefix).map(|rest| (*kind, rest)));

        if let Some((raw_kind, rest)) = matched {
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if !name.is_empty() {
                let end_idx = find_rust_block_end(&lines, idx);
                let end_line = end_idx + 1;
                let (snippet, start_byte, end_byte) = slice_lines(src, &starts, line_no, end_line);
                let span = SourceSpan {
                    start_line: line_no,
                    end_line,
                    start_byte,
                    end_byte,
                };
                let kind = if raw_kind == "function" && next_is_test {
                    "test"
                } else {
                    raw_kind
                };
                next_is_test = false;
                let sym_key = format!("{file_path}::{name}");
                out.symbols.push(ExtractedSymbol {
                    kind: kind.to_string(),
                    key: sym_key.clone(),
                    label: name,
                    file_path: file_path.to_string(),
                    span,
                    content: snippet,
                    parent_key: Some(file_key.clone()),
                    metadata: BTreeMap::new(),
                });
                out.refs.push(ExtractedRef {
                    from_key: file_key.clone(),
                    relation: "declares".to_string(),
                    target_key: sym_key,
                    resolution: ResolutionKind::Static,
                    reason: None,
                    file_path: file_path.to_string(),
                    span,
                });
                idx = end_idx + 1;
                continue;
            }
        }

        if !trimmed.is_empty() && !trimmed.starts_with("#[") && !trimmed.starts_with("//") {
            next_is_test = false;
        }
        idx += 1;
    }

    out
}

fn find_rust_block_end(lines: &[&str], start_idx: usize) -> usize {
    let mut depth = 0i32;
    let mut seen_open = false;
    for (idx, line) in lines.iter().enumerate().skip(start_idx) {
        for ch in line.chars() {
            if ch == '{' {
                depth += 1;
                seen_open = true;
            } else if ch == '}' {
                depth -= 1;
            }
        }
        if seen_open && depth <= 0 {
            return idx;
        }
        if !seen_open && line.trim_end().ends_with(';') {
            return idx;
        }
    }
    start_idx
}

// ---------------------------------------------------------------------------
// Indexing into KnowledgeStore (GraphNamespace::Application)
// ---------------------------------------------------------------------------

/// Indexes allowlisted workspace source files for one frozen revision into `KnowledgeStore`
/// under `application:<workspace_id>`, publishing snapshot + manifest atomically.
pub fn index_application(
    store: &mut KnowledgeStore,
    workspace_id: &str,
    revision: &str,
    files: &[AppSourceFile],
    observed_at: &str,
) -> Result<ApplicationIndexReport, StoreError> {
    if workspace_id.trim().is_empty() {
        return Err(StoreError::from(
            "KNOWLEDGE_SCOPE_INVALID: Application indexing requires a non-empty workspace_id."
                .to_string(),
        ));
    }
    if revision.trim().is_empty() {
        return Err(StoreError::from(
            "KNOWLEDGE_REVISION_INVALID: Application indexing requires a non-empty revision."
                .to_string(),
        ));
    }
    if files.is_empty() {
        return Err(StoreError::from(
            "APP_INDEX_EMPTY: No source files supplied for application indexing.".to_string(),
        ));
    }

    let mut normalized_files: BTreeMap<String, &str> = BTreeMap::new();
    for file in files {
        let clean = validate_relative_path(&file.path)?;
        if normalized_files
            .insert(clean.clone(), file.content.as_str())
            .is_some()
        {
            return Err(StoreError::from(format!(
                "APP_PATH_DUPLICATE: Duplicate source file path '{clean}' in application index input."
            )));
        }
    }

    let ns_owned = scoped_namespace(workspace_id, GraphNamespace::Application);
    let ns = ns_owned.as_str();
    let scope_version = APP_SCOPE_VERSION;

    let mut source_rows: BTreeMap<String, Value> = BTreeMap::new();
    let mut node_rows: BTreeMap<String, Value> = BTreeMap::new();
    let mut edge_rows: BTreeMap<String, Value> = BTreeMap::new();

    // Map from symbol key -> (node_id, source_id) for cross-file edge resolution.
    let mut symbol_index: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut all_refs: Vec<(ExtractedRef, String)> = Vec::new();
    let mut extractions: Vec<(&str, FileExtraction)> = Vec::new();

    let mut symbols_indexed = 0usize;
    let mut routes_indexed = 0usize;
    let mut tests_indexed = 0usize;

    for (path, content) in &normalized_files {
        let file_sha = sha256_hex(content.as_bytes());
        let file_src_id = source_id(ns, scope_version, "app_file", path);
        let line_count = content.lines().count().max(1);
        let file_span = SourceSpan {
            start_line: 1,
            end_line: line_count,
            start_byte: 0,
            end_byte: content.len(),
        };

        source_rows.insert(
            file_src_id.clone(),
            json!({
                "namespace": ns,
                "version": scope_version,
                "type": "app_file",
                "key": path,
                "title": path,
                "location": path,
                "revision": revision,
                "digest": file_sha,
                "metadata": {
                    "workspace_id": workspace_id,
                    "byte_len": content.len(),
                    "line_count": line_count,
                },
            }),
        );

        let file_key = format!("file:{path}");
        let file_node_id = node_id(ns, scope_version, "file", &file_key);
        node_rows.insert(
            file_node_id.clone(),
            json!({
                "namespace": ns,
                "version": scope_version,
                "type": "file",
                "key": file_key,
                "label": path,
                "source_ids": [file_src_id],
                "metadata": {
                    "file_path": path,
                    "span": file_span.format_lines(),
                    "start_byte": file_span.start_byte,
                    "end_byte": file_span.end_byte,
                    "revision": revision,
                    "resolution": ResolutionKind::Static.as_str(),
                    "content": content,
                    "content_sha256": file_sha,
                    "source_id": file_src_id,
                },
            }),
        );
        symbol_index.insert(file_key, (file_node_id, file_src_id.clone()));

        let extraction = if has_extension_ignore_case(path, "php") {
            extract_php_file(path, php_part(path, content))
        } else if has_extension_ignore_case(path, "rs") {
            extract_rust_file(path, content)
        } else {
            FileExtraction::default()
        };
        extractions.push((path, extraction));
    }

    laravel::add_links(&normalized_files, &mut extractions);

    for (path, extraction) in extractions {
        let file_src_id = source_id(ns, scope_version, "app_file", path);
        for sym in extraction.symbols {
            let sym_sha = sha256_hex(sym.content.as_bytes());
            let sym_node_id = node_id(ns, scope_version, &sym.kind, &sym.key);
            if node_rows.contains_key(&sym_node_id) {
                continue;
            }
            let mut meta = serde_json::Map::new();
            for (k, v) in sym.metadata {
                meta.insert(k, v);
            }
            meta.insert("file_path".to_string(), json!(sym.file_path));
            meta.insert("span".to_string(), json!(sym.span.format_lines()));
            meta.insert("start_byte".to_string(), json!(sym.span.start_byte));
            meta.insert("end_byte".to_string(), json!(sym.span.end_byte));
            meta.insert("revision".to_string(), json!(revision));
            meta.insert(
                "resolution".to_string(),
                json!(ResolutionKind::Static.as_str()),
            );
            meta.insert("content".to_string(), json!(sym.content));
            meta.insert("content_sha256".to_string(), json!(sym_sha));
            meta.insert("source_id".to_string(), json!(file_src_id));
            if let Some(ref parent) = sym.parent_key {
                meta.insert("parent".to_string(), json!(parent));
            }

            if sym.kind == "route" {
                routes_indexed += 1;
            } else if sym.kind == "test" {
                tests_indexed += 1;
            } else {
                symbols_indexed += 1;
            }

            node_rows.insert(
                sym_node_id.clone(),
                json!({
                    "namespace": ns,
                    "version": scope_version,
                    "type": sym.kind,
                    "key": sym.key,
                    "label": sym.label,
                    "source_ids": [file_src_id],
                    "metadata": Value::Object(meta),
                }),
            );
            symbol_index.insert(sym.key.clone(), (sym_node_id, file_src_id.clone()));
        }

        for r in extraction.refs {
            all_refs.push((r, file_src_id.clone()));
        }
    }

    // Resolve edges across all indexed files; create explicit framework_seam or unresolved
    // target nodes whenever a target is external or dynamically dispatched.
    let mut resolved_edges = 0usize;
    let mut unresolved_edges = 0usize;
    let mut framework_seams_seen: BTreeSet<String> = BTreeSet::new();

    let ancestors = php_ancestors(&all_refs);

    for (mut r, src_id) in all_refs {
        let Some((from_id, _)) = symbol_index.get(&r.from_key).cloned() else {
            continue;
        };
        if matches!(r.relation.as_str(), "calls" | "tests")
            && !symbol_index.contains_key(&r.target_key)
            && let Some(declared) = inherited_php_method(&r.target_key, &ancestors, &symbol_index)
        {
            r.target_key = declared;
            r.reason = Some("inherited_method".to_string());
        }

        let (to_id, final_resolution, final_reason) = if r.resolution == ResolutionKind::Unresolved
        {
            let target_node_id = ensure_placeholder_node(
                &mut node_rows,
                ns,
                scope_version,
                "unresolved",
                &r.target_key,
                &r.file_path,
                r.span,
                revision,
                &src_id,
                ResolutionKind::Unresolved,
                r.reason.as_deref(),
            );
            (target_node_id, ResolutionKind::Unresolved, r.reason)
        } else if let Some((existing_to_id, _)) = symbol_index.get(&r.target_key) {
            (existing_to_id.clone(), r.resolution, r.reason)
        } else if is_framework_namespace(&r.target_key) || r.relation == "uses_framework_seam" {
            framework_seams_seen.insert(r.target_key.clone());
            let target_node_id = ensure_placeholder_node(
                &mut node_rows,
                ns,
                scope_version,
                "framework_seam",
                &r.target_key,
                &r.file_path,
                r.span,
                revision,
                &src_id,
                ResolutionKind::Static,
                r.reason.as_deref(),
            );
            (target_node_id, ResolutionKind::Static, r.reason)
        } else {
            // Static reference to a symbol not found in the indexed workspace: record explicitly
            // as unresolved rather than inventing a fake local definition.
            let target_node_id = ensure_placeholder_node(
                &mut node_rows,
                ns,
                scope_version,
                "unresolved",
                &r.target_key,
                &r.file_path,
                r.span,
                revision,
                &src_id,
                ResolutionKind::Unresolved,
                Some("target_not_in_indexed_scope"),
            );
            // These reasons say what the code does with the class, wherever it is declared.
            let kept = r.reason.filter(|reason| {
                reason.starts_with("bound_to:")
                    || matches!(
                        reason.as_str(),
                        "binding_concrete" | "class_reference_in_test"
                    )
            });
            (
                target_node_id,
                ResolutionKind::Unresolved,
                Some(kept.unwrap_or_else(|| "target_not_in_indexed_scope".to_string())),
            )
        };

        let edge_key = format!("{}|{}|{}", r.relation, from_id, to_id);
        if let Some(existing) = edge_rows.get_mut(&edge_key) {
            // One method can bind a contract twice, in two branches. The edge keeps both classes.
            if r.relation == "binds"
                && let Some(class) = final_reason
                    .as_deref()
                    .and_then(|x| x.strip_prefix("bound_to:"))
                && let Some(Value::String(known)) = existing.pointer_mut("/metadata/reason")
                && !known
                    .trim_start_matches("bound_to:")
                    .split(',')
                    .any(|c| c == class)
            {
                known.push(',');
                known.push_str(class);
            }
            // A test that names a class and also constructs it is recorded as constructing it.
            if r.relation == "tests"
                && matches!(
                    final_reason.as_deref(),
                    None | Some("target_not_in_indexed_scope")
                )
                && let Some(metadata) = existing["metadata"].as_object_mut()
            {
                metadata.remove("reason");
            }
            continue;
        }
        if final_resolution == ResolutionKind::Unresolved {
            unresolved_edges += 1;
        } else {
            resolved_edges += 1;
        }

        let mut edge_meta = serde_json::Map::new();
        edge_meta.insert("resolution".to_string(), json!(final_resolution.as_str()));
        edge_meta.insert("from_key".to_string(), json!(r.from_key));
        edge_meta.insert("to_key".to_string(), json!(r.target_key));
        edge_meta.insert("file_path".to_string(), json!(r.file_path));
        edge_meta.insert("span".to_string(), json!(r.span.format_lines()));
        if let Some(reason) = final_reason {
            edge_meta.insert("reason".to_string(), json!(reason));
        }

        edge_rows.insert(
            edge_key,
            json!({
                "namespace": ns,
                "version": scope_version,
                "relation": r.relation,
                "from": from_id,
                "to": to_id,
                "source_ids": [src_id],
                "metadata": Value::Object(edge_meta),
            }),
        );
    }

    let sources: Vec<Value> = source_rows.into_values().collect();
    let nodes: Vec<Value> = node_rows.into_values().collect();
    let edges: Vec<Value> = edge_rows.into_values().collect();

    let snapshot = GraphSnapshot::new(ns, scope_version, sources, nodes, edges)?;
    let snapshot_sha256 = snapshot.snapshot_digest();

    let stats = ApplicationIndexStats {
        files_indexed: normalized_files.len(),
        symbols_indexed,
        routes_indexed,
        tests_indexed,
        resolved_edges,
        unresolved_edges,
        framework_seams: framework_seams_seen.len(),
    };

    let manifest = SourceManifest {
        workspace_id: workspace_id.to_string(),
        namespace: GraphNamespace::Application,
        scope_version: scope_version.to_string(),
        revision: revision.to_string(),
        lock_hash: None,
        package_name: None,
        package_version: None,
        docs_revision: None,
        compatibility: VersionCompatibility::Supported,
        observed_at: observed_at.to_string(),
        watermark: Some(revision.to_string()),
        status: SourceStatus::Available,
        snapshot_sha256,
        manifest_sha256: String::new(),
        metadata: json!({
            "files_indexed": stats.files_indexed,
            "symbols_indexed": stats.symbols_indexed,
            "routes_indexed": stats.routes_indexed,
            "tests_indexed": stats.tests_indexed,
            "resolved_edges": stats.resolved_edges,
            "unresolved_edges": stats.unresolved_edges,
            "framework_seams": stats.framework_seams,
        }),
    }
    .with_computed_digest();

    store.publish_snapshot_with_manifest(&snapshot, &manifest)?;
    Ok(ApplicationIndexReport { manifest, stats })
}

/// Maps each class to its traits, then its parent, then its interfaces: PHP's lookup order.
fn php_ancestors(refs: &[(ExtractedRef, String)]) -> BTreeMap<String, Vec<String>> {
    let mut ancestors: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for relation in ["uses_trait", "extends", "implements"] {
        for (r, _) in refs.iter().filter(|(r, _)| r.relation == relation) {
            ancestors
                .entry(r.from_key.clone())
                .or_default()
                .push(r.target_key.clone());
        }
    }
    ancestors
}

/// Finds the indexed trait, parent, or interface that declares `Class::method`.
fn inherited_php_method(
    target_key: &str,
    ancestors: &BTreeMap<String, Vec<String>>,
    symbol_index: &BTreeMap<String, (String, String)>,
) -> Option<String> {
    let (class, method) = target_key.split_once("::")?;
    let mut seen = BTreeSet::new();
    let mut pending = vec![class];
    while let Some(current) = pending.pop() {
        if !seen.insert(current) {
            continue;
        }
        let key = format!("{current}::{method}");
        if symbol_index.contains_key(&key) {
            return Some(key);
        }
        if let Some(next) = ancestors.get(current) {
            pending.extend(next.iter().rev().map(String::as_str));
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn ensure_placeholder_node(
    node_rows: &mut BTreeMap<String, Value>,
    ns: &str,
    scope_version: &str,
    kind: &str,
    key: &str,
    file_path: &str,
    span: SourceSpan,
    revision: &str,
    src_id: &str,
    resolution: ResolutionKind,
    reason: Option<&str>,
) -> String {
    let nid = node_id(ns, scope_version, kind, key);
    node_rows.entry(nid.clone()).or_insert_with(|| {
        let content = match reason {
            Some(r) => format!("{kind}: {key} ({r})"),
            None => format!("{kind}: {key}"),
        };
        let content_sha256 = sha256_hex(content.as_bytes());
        let mut meta = serde_json::Map::new();
        meta.insert("file_path".to_string(), json!(file_path));
        meta.insert("span".to_string(), json!(span.format_lines()));
        meta.insert("start_byte".to_string(), json!(span.start_byte));
        meta.insert("end_byte".to_string(), json!(span.end_byte));
        meta.insert("revision".to_string(), json!(revision));
        meta.insert("resolution".to_string(), json!(resolution.as_str()));
        meta.insert("content".to_string(), json!(content));
        meta.insert("content_sha256".to_string(), json!(content_sha256));
        meta.insert("source_id".to_string(), json!(src_id));
        if let Some(r) = reason {
            meta.insert("reason".to_string(), json!(r));
        }
        json!({
            "namespace": ns,
            "version": scope_version,
            "type": kind,
            "key": key,
            "label": key,
            "source_ids": [src_id],
            "metadata": Value::Object(meta),
        })
    });
    nid
}

/// Collects allowlisted files from `root` and indexes them atomically into `KnowledgeStore`.
pub fn index_workspace_directory(
    store: &mut KnowledgeStore,
    workspace_id: &str,
    revision: &str,
    root: &Path,
    config: &AppIndexConfig,
    observed_at: &str,
) -> Result<(ApplicationIndexReport, Vec<SkippedFile>), StoreError> {
    let collected = collect_workspace_files(root, config)?;
    let report = index_application(store, workspace_id, revision, &collected.files, observed_at)?;
    Ok((report, collected.skipped))
}

// ---------------------------------------------------------------------------
// Retrieval with strict workspace isolation, stale detection & tamper checks
// ---------------------------------------------------------------------------

fn invalid_retrieval(
    workspace_id: &str,
    expected_revision: &str,
    manifest: Option<&SourceManifest>,
    reason: String,
) -> ApplicationRetrievalResult {
    ApplicationRetrievalResult {
        status: SourceStatus::Invalid,
        workspace_id: workspace_id.to_string(),
        expected_revision: expected_revision.to_string(),
        indexed_revision: manifest.map(|m| m.revision.clone()),
        manifest_sha256: manifest.map(|m| m.manifest_sha256.clone()),
        items: Vec::new(),
        unresolved_edges: Vec::new(),
        truncated: false,
        reason,
    }
}

fn kind_rank(kind: &str) -> u8 {
    match kind {
        "controller" | "model" | "provider" | "class" | "interface" | "trait" | "enum"
        | "struct" | "event" | "job" => 0,
        "method" | "function" => 1,
        "route" | "binding" => 2,
        "test" => 3,
        "framework_seam" => 4,
        "file" => 5,
        _ => 6,
    }
}

/// Retrieves bounded, verified application evidence for `workspace_id` pinned to
/// `expected_revision`.
///
/// Fails closed:
/// - Empty `workspace_id` -> `SourceStatus::Unauthorized`
/// - Empty `expected_revision` -> `SourceStatus::Invalid`
/// - Missing manifest or deleted snapshot -> `SourceStatus::Missing`
/// - Indexed revision != `expected_revision` -> `SourceStatus::Stale`
/// - Tampered manifest, snapshot digest mismatch, or recomputed `content_sha256` mismatch
///   -> `SourceStatus::Invalid`
pub fn retrieve_application_evidence(
    store: &KnowledgeStore,
    workspace_id: &str,
    expected_revision: &str,
    concept: &str,
    depth: i64,
    limit: i64,
    relations: &[&str],
) -> Result<ApplicationRetrievalResult, StoreError> {
    if workspace_id.trim().is_empty() {
        return Ok(ApplicationRetrievalResult {
            status: SourceStatus::Unauthorized,
            workspace_id: workspace_id.to_string(),
            expected_revision: expected_revision.to_string(),
            indexed_revision: None,
            manifest_sha256: None,
            items: Vec::new(),
            unresolved_edges: Vec::new(),
            truncated: false,
            reason: "Application evidence retrieval requires a non-empty workspace_id.".to_string(),
        });
    }
    if expected_revision.trim().is_empty() {
        return Ok(invalid_retrieval(
            workspace_id,
            expected_revision,
            None,
            "Application evidence retrieval requires a non-empty expected_revision.".to_string(),
        ));
    }

    let graph_namespace = scoped_namespace(workspace_id, GraphNamespace::Application);
    let Some(manifest) =
        store.get_manifest(workspace_id, GraphNamespace::Application, APP_SCOPE_VERSION)?
    else {
        return Ok(ApplicationRetrievalResult {
            status: SourceStatus::Missing,
            workspace_id: workspace_id.to_string(),
            expected_revision: expected_revision.to_string(),
            indexed_revision: None,
            manifest_sha256: None,
            items: Vec::new(),
            unresolved_edges: Vec::new(),
            truncated: false,
            reason: format!("No application index manifest found for workspace '{workspace_id}'."),
        });
    };

    if !manifest.verify_digest() {
        return Ok(invalid_retrieval(
            workspace_id,
            expected_revision,
            Some(&manifest),
            format!(
                "Application manifest digest verification failed for workspace '{workspace_id}'."
            ),
        ));
    }

    if manifest.revision != expected_revision {
        return Ok(ApplicationRetrievalResult {
            status: SourceStatus::Stale,
            workspace_id: workspace_id.to_string(),
            expected_revision: expected_revision.to_string(),
            indexed_revision: Some(manifest.revision.clone()),
            manifest_sha256: Some(manifest.manifest_sha256.clone()),
            items: Vec::new(),
            unresolved_edges: Vec::new(),
            truncated: false,
            reason: format!(
                "Application index for workspace '{workspace_id}' is at revision '{}', which does not match expected revision '{expected_revision}'.",
                manifest.revision
            ),
        });
    }

    let live_snapshot = match store.load_snapshot(&graph_namespace, APP_SCOPE_VERSION) {
        Ok(snapshot) => snapshot,
        Err(err) => {
            return Ok(invalid_retrieval(
                workspace_id,
                expected_revision,
                Some(&manifest),
                format!(
                    "Stored application snapshot for workspace '{workspace_id}' could not be validated: {}",
                    err.message
                ),
            ));
        }
    };
    let Some(live_snapshot) = live_snapshot else {
        return Ok(ApplicationRetrievalResult {
            status: SourceStatus::Missing,
            workspace_id: workspace_id.to_string(),
            expected_revision: expected_revision.to_string(),
            indexed_revision: Some(manifest.revision.clone()),
            manifest_sha256: Some(manifest.manifest_sha256.clone()),
            items: Vec::new(),
            unresolved_edges: Vec::new(),
            truncated: false,
            reason: format!(
                "Application manifest for workspace '{workspace_id}' has no stored snapshot; source is missing."
            ),
        });
    };

    let live_digest = live_snapshot.snapshot_digest();
    if live_digest != manifest.snapshot_sha256 {
        return Ok(invalid_retrieval(
            workspace_id,
            expected_revision,
            Some(&manifest),
            format!(
                "Stored application snapshot digest '{live_digest}' does not match manifest snapshot_sha256 '{}' for workspace '{workspace_id}'.",
                manifest.snapshot_sha256
            ),
        ));
    }

    let query = GraphQuery::new(
        &graph_namespace,
        APP_SCOPE_VERSION,
        concept,
        depth,
        limit,
        relations,
    )?;
    let result = store.query(&query)?;

    // Build incident edge summaries per node_id and collect explicit unresolved edges.
    let mut edges_by_node: BTreeMap<String, Vec<ApplicationEdgeSummary>> = BTreeMap::new();
    let mut unresolved_edges: Vec<ApplicationEdgeSummary> = Vec::new();
    for edge in &result.edges {
        let relation = edge["relation"].as_str().unwrap_or_default().to_string();
        let from_id = edge["from"].as_str().unwrap_or_default().to_string();
        let to_id = edge["to"].as_str().unwrap_or_default().to_string();
        let meta = edge.get("metadata").and_then(Value::as_object);
        let from_key = meta
            .and_then(|m| m.get("from_key"))
            .and_then(Value::as_str)
            .unwrap_or(&from_id)
            .to_string();
        let to_key = meta
            .and_then(|m| m.get("to_key"))
            .and_then(Value::as_str)
            .unwrap_or(&to_id)
            .to_string();
        let resolution = meta
            .and_then(|m| m.get("resolution"))
            .and_then(Value::as_str)
            .map(ResolutionKind::parse)
            .unwrap_or(ResolutionKind::Static);
        let reason = meta
            .and_then(|m| m.get("reason"))
            .and_then(Value::as_str)
            .map(str::to_string);

        let summary = ApplicationEdgeSummary {
            relation,
            from: from_key,
            to: to_key,
            resolution,
            reason,
        };
        if resolution == ResolutionKind::Unresolved {
            unresolved_edges.push(summary.clone());
        }
        edges_by_node
            .entry(from_id)
            .or_default()
            .push(summary.clone());
        edges_by_node.entry(to_id).or_default().push(summary);
    }
    unresolved_edges.sort();
    unresolved_edges.dedup();

    let mut items = Vec::new();
    for node in &result.nodes {
        let nid = node["id"].as_str().unwrap_or_default().to_string();
        let kind = node["type"].as_str().unwrap_or_default().to_string();
        let symbol = node["key"].as_str().unwrap_or_default().to_string();
        let label = node["label"].as_str().unwrap_or_default().to_string();
        let Some(meta) = node.get("metadata").and_then(Value::as_object) else {
            return Ok(invalid_retrieval(
                workspace_id,
                expected_revision,
                Some(&manifest),
                format!("Application node '{symbol}' has no metadata object."),
            ));
        };
        let Some(content) = meta.get("content").and_then(Value::as_str) else {
            return Ok(invalid_retrieval(
                workspace_id,
                expected_revision,
                Some(&manifest),
                format!("Application node '{symbol}' has no stored content."),
            ));
        };
        let stored_sha = meta
            .get("content_sha256")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let actual_sha = sha256_hex(content.as_bytes());
        if stored_sha != actual_sha {
            return Ok(invalid_retrieval(
                workspace_id,
                expected_revision,
                Some(&manifest),
                format!(
                    "Application node '{symbol}' content_sha256 '{stored_sha}' does not match recomputed digest '{actual_sha}'."
                ),
            ));
        }

        let mut related = edges_by_node.remove(&nid).unwrap_or_default();
        related.sort();
        related.dedup();

        items.push(ApplicationEvidence {
            node_id: nid,
            kind,
            symbol,
            label,
            file_path: meta
                .get("file_path")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            span: meta
                .get("span")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            start_byte: meta.get("start_byte").and_then(Value::as_u64).unwrap_or(0) as usize,
            end_byte: meta.get("end_byte").and_then(Value::as_u64).unwrap_or(0) as usize,
            revision: meta
                .get("revision")
                .and_then(Value::as_str)
                .unwrap_or(expected_revision)
                .to_string(),
            resolution: meta
                .get("resolution")
                .and_then(Value::as_str)
                .map(ResolutionKind::parse)
                .unwrap_or(ResolutionKind::Static),
            content: content.to_string(),
            content_sha256: actual_sha,
            source_id: meta
                .get("source_id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            related_edges: related,
        });
    }

    let concept_lower = concept.to_ascii_lowercase();
    items.sort_by(|a, b| {
        let a_exact = !a.symbol.to_ascii_lowercase().contains(&concept_lower);
        let b_exact = !b.symbol.to_ascii_lowercase().contains(&concept_lower);
        (
            a_exact,
            kind_rank(&a.kind),
            &a.symbol,
            &a.file_path,
            &a.node_id,
        )
            .cmp(&(
                b_exact,
                kind_rank(&b.kind),
                &b.symbol,
                &b.file_path,
                &b.node_id,
            ))
    });

    Ok(ApplicationRetrievalResult {
        status: SourceStatus::Available,
        workspace_id: workspace_id.to_string(),
        expected_revision: expected_revision.to_string(),
        indexed_revision: Some(manifest.revision.clone()),
        manifest_sha256: Some(manifest.manifest_sha256.clone()),
        items,
        unresolved_edges,
        truncated: result.truncated,
        reason: format!(
            "Retrieved verified application evidence for workspace '{workspace_id}' at revision '{expected_revision}'."
        ),
    })
}
