//! Installed package versions, ported from `src/Knowledge/ComposerLock.php`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::laravel_version::major_from_version;

/// What `ComposerLock::read` reports about a lock file, without the file path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockSummary {
    /// Package name and version pairs in PHP array order.
    pub packages: Vec<(String, String)>,
    /// The version of `laravel/framework`, when it is installed.
    pub laravel: Option<String>,
    /// The first run of ASCII digits in `laravel`.
    pub laravel_major: Option<String>,
    /// Lowercase hex SHA-256 of the lock file's bytes.
    pub lock_hash: String,
}

impl LockSummary {
    /// Looks up the exact locked version of a package by name.
    pub fn package_version(&self, name: &str) -> Option<&str> {
        self.packages
            .iter()
            .find(|(pkg, _)| pkg == name)
            .map(|(_, ver)| ver.as_str())
    }
}

/// Detailed locked package metadata including exact version and source/dist references.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedPackage {
    pub name: String,
    pub version: String,
    pub source_reference: Option<String>,
    pub dist_reference: Option<String>,
    pub dev: bool,
}

/// Extended lock summary carrying per-package source/dist references for exact-version
/// framework documentation and source pinning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetailedLockSummary {
    pub packages: Vec<LockedPackage>,
    pub laravel: Option<String>,
    pub laravel_major: Option<String>,
    pub lock_hash: String,
}

impl DetailedLockSummary {
    /// Looks up a locked package by exact name.
    pub fn get(&self, name: &str) -> Option<&LockedPackage> {
        self.packages.iter().find(|p| p.name == name)
    }

    /// Converts into the PHP-compatible `LockSummary`.
    pub fn to_lock_summary(&self) -> LockSummary {
        LockSummary {
            packages: self
                .packages
                .iter()
                .map(|p| (p.name.clone(), p.version.clone()))
                .collect(),
            laravel: self.laravel.clone(),
            laravel_major: self.laravel_major.clone(),
            lock_hash: self.lock_hash.clone(),
        }
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn bucket_values<'a>(root: &'a Value, key: &str) -> Vec<&'a Value> {
    match root.get(key) {
        Some(Value::Array(arr)) => arr.iter().collect(),
        Some(Value::Object(map)) => map.values().collect(),
        _ => Vec::new(),
    }
}

/// Mirrors `ComposerLock::read` on the contents of `composer.lock`.
pub fn summarize(contents: &str) -> Result<LockSummary, String> {
    let detailed = summarize_detailed(contents)?;
    Ok(detailed.to_lock_summary())
}

/// Parses `composer.lock` preserving exact package versions plus `source.reference` and
/// `dist.reference` for framework version and source identity pinning.
pub fn summarize_detailed(contents: &str) -> Result<DetailedLockSummary, String> {
    let lock: Value = serde_json::from_str(contents)
        .map_err(|_| "COMPOSER_LOCK_INVALID: composer.lock is not valid JSON.".to_string())?;
    let lock_hash = sha256_hex(contents.as_bytes());

    let mut packages: Vec<LockedPackage> = Vec::new();
    if lock.is_object() {
        for (bucket, is_dev) in [("packages", false), ("packages-dev", true)] {
            for entry in bucket_values(&lock, bucket) {
                let Some(obj) = entry.as_object() else {
                    continue;
                };
                let Some(name) = obj.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let Some(version) = obj.get("version").and_then(Value::as_str) else {
                    continue;
                };
                if name.is_empty() || version.is_empty() {
                    continue;
                }
                let normalized_version = version.trim_start_matches('v').to_string();
                let source_reference = obj
                    .get("source")
                    .and_then(Value::as_object)
                    .and_then(|s| s.get("reference"))
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
                let dist_reference = obj
                    .get("dist")
                    .and_then(Value::as_object)
                    .and_then(|d| d.get("reference"))
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);

                let record = LockedPackage {
                    name: name.to_string(),
                    version: normalized_version,
                    source_reference,
                    dist_reference,
                    dev: is_dev,
                };
                if let Some(existing) = packages.iter_mut().find(|p| p.name == name) {
                    *existing = record;
                } else {
                    packages.push(record);
                }
            }
        }
    }

    let laravel = packages
        .iter()
        .find(|p| p.name == "laravel/framework")
        .map(|p| p.version.clone());
    let laravel_major = laravel.as_deref().and_then(major_from_version);

    Ok(DetailedLockSummary {
        packages,
        laravel,
        laravel_major,
        lock_hash,
    })
}
