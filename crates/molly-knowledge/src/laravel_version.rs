//! Laravel major-version checks, ported from `src/Knowledge/LaravelVersion.php`.

/// The first run of ASCII digits in `version`, as PHP `preg_match('/(\d+)/', ...)` finds it
/// without the `u` modifier, so non-ASCII digits never match. Leading zeros are kept.
/// `None` when there is no ASCII digit.
pub fn major_from_version(version: &str) -> Option<String> {
    version.char_indices().find_map(|(i, c)| {
        if c.is_ascii_digit() {
            Some(
                version[i..]
                    .chars()
                    .take_while(|&c| c.is_ascii_digit())
                    .collect(),
            )
        } else {
            None
        }
    })
}

/// Mirrors `LaravelVersion::current` once the installed major is known: `Ok(installed)`
/// when `requested` is `None`, empty, or exactly equal to `installed`; otherwise
/// `Err("KNOWLEDGE_VERSION_MISMATCH: Laravel {installed} is installed, not Laravel {requested}.")`.
pub fn check_requested(installed: &str, requested: Option<&str>) -> Result<String, String> {
    match requested {
        Some(req) if req.is_empty() || req == installed => Ok(installed.to_string()),
        Some(req) => Err(format!(
            "KNOWLEDGE_VERSION_MISMATCH: Laravel {} is installed, not Laravel {}.",
            installed, req
        )),
        None => Ok(installed.to_string()),
    }
}

/// Mirrors `LaravelVersion::installedMajor` for a version string that the caller already looked
/// up (`None` when no installed version could be found). PHP throws
/// `KNOWLEDGE_VERSION_UNKNOWN: Molly could not determine the installed Laravel major version.`
/// when the version is not a string or has no ASCII digit run, so this returns that message as
/// `Err`. Otherwise it is `Ok` with the first ASCII digit run, as `major_from_version` finds it.
#[allow(unused_variables)]
pub fn known_major(version: Option<&str>) -> Result<String, String> {
    todo!("MME-9513: map a missing installed version to KNOWLEDGE_VERSION_UNKNOWN")
}
