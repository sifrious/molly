//! Laravel major-version checks, ported from `src/Knowledge/LaravelVersion.php`.

/// The first run of ASCII digits in `version`, as PHP `preg_match('/(\d+)/', ...)` finds it
/// without the `u` modifier, so non-ASCII digits never match. Leading zeros are kept.
/// `None` when there is no ASCII digit.
pub fn major_from_version(_version: &str) -> Option<String> {
    todo!("MME-9513: port LaravelVersion::installedMajor's version match")
}

/// Mirrors `LaravelVersion::current` once the installed major is known: `Ok(installed)`
/// when `requested` is `None`, empty, or exactly equal to `installed`; otherwise
/// `Err("KNOWLEDGE_VERSION_MISMATCH: Laravel {installed} is installed, not Laravel {requested}.")`.
pub fn check_requested(_installed: &str, _requested: Option<&str>) -> Result<String, String> {
    todo!("MME-9513: port LaravelVersion::current")
}
