//! Installed package versions, ported from `src/Knowledge/ComposerLock.php`.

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

/// Mirrors `ComposerLock::read` on the contents of `composer.lock`:
///
/// - Contents that are not valid JSON (including "") give
///   `Err("COMPOSER_LOCK_INVALID: composer.lock is not valid JSON.")`.
/// - The `packages` bucket is read first, then `packages-dev`. A bucket may be a JSON array
///   or object (its values are read in order); any other bucket value, or a top-level value
///   that is not an object, contributes nothing.
/// - Entries that are not objects are skipped, and so are entries whose `name` or `version`
///   is missing, not a string, or "".
/// - The stored version has every leading `v` removed (PHP `ltrim($version, 'v')`), after the
///   non-empty check, so "v" is stored as "".
/// - A repeated name replaces the earlier version but keeps the earlier position, as a PHP
///   array does.
pub fn summarize(_contents: &str) -> Result<LockSummary, String> {
    todo!("MME-9513: port ComposerLock::read")
}
