//! Reviews cached by the digest of the exact request. The request holds every file's bytes, so
//! the cache is keyed by file hash: a changed byte, model or prompt is a miss. Only validated
//! reviews are stored; a failed request is never cached. A cached review is validated again,
//! exactly as a fresh reply is, before it is used.
//!
//! The cache does not defend against an agent that can write its directory: such an agent can
//! store any review that passes validation. Keep the directory under Molly's own state
//! directory, which agents do not write.

use std::fs;
use std::io;
use std::path::PathBuf;

use molly_complexity::structure::php_encode;
use serde_json::{Value, json};

/// One cached review: the model that answered and the review as `Review::to_value()` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct CachedReview {
    pub model: String,
    pub review: Value,
}

pub trait ReviewCache: Send + Sync {
    fn get(&self, key: &str) -> Option<CachedReview>;
    fn put(&self, key: &str, review: &CachedReview) -> io::Result<()>;
}

/// No cache: every review asks the model.
pub struct NoCache;

impl ReviewCache for NoCache {
    fn get(&self, _key: &str) -> Option<CachedReview> {
        None
    }

    fn put(&self, _key: &str, _review: &CachedReview) -> io::Result<()> {
        Ok(())
    }
}

/// One private JSON file per key under a directory, e.g. `<state>/tarpit/cache/`.
pub struct DirCache {
    root: PathBuf,
}

impl DirCache {
    pub fn new(root: impl Into<PathBuf>) -> DirCache {
        DirCache { root: root.into() }
    }

    fn path(&self, key: &str) -> Option<PathBuf> {
        let safe = key.len() == 64 && key.bytes().all(|byte| byte.is_ascii_hexdigit());
        safe.then(|| self.root.join(format!("{key}.json")))
    }
}

impl ReviewCache for DirCache {
    fn get(&self, key: &str) -> Option<CachedReview> {
        let path = self.path(key)?;
        // A symlink or anything but a regular file is not a cache entry.
        if !fs::symlink_metadata(&path).ok()?.file_type().is_file() {
            return None;
        }
        let text = fs::read_to_string(&path).ok()?;
        let value: Value = serde_json::from_str(&text).ok()?;
        if value["schema_version"] != "tarpit-cache.v1" || value["key"] != key {
            return None;
        }
        Some(CachedReview {
            model: value["model"].as_str()?.to_owned(),
            review: value["review"].clone(),
        })
    }

    fn put(&self, key: &str, review: &CachedReview) -> io::Result<()> {
        let path = self.path(key).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "cache key is not a SHA-256")
        })?;
        let document = json!({
            "schema_version": "tarpit-cache.v1",
            "key": key,
            "model": review.model,
            "review": review.review,
        });
        crate::receipt::write_private(&path, &(php_encode(&document, true) + "\n"))
    }
}
