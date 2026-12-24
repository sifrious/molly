//! The workspace reads of `ProjectSeamGraph`: `composer.lock` through `ComposerLock::read` and the
//! target file through `Workspace::read`.

use std::path::Path;

use regex::Regex;

use crate::seam_error::SeamFailure;
use crate::seam_graph_project::{Lock, Target, closed};
use crate::seam_graph_records::sha256_hex;

/// `config('molly.max_file_bytes')`.
const MAX_FILE_BYTES: u64 = 65_536;

/// `ComposerLock::read`, where a `RuntimeException` leaves no packages and no hash.
pub fn read_lock(workspace: &Path) -> Result<Lock, SeamFailure> {
    let path = workspace.join("composer.lock");
    if !path.is_file() {
        return Ok(Lock::default());
    }
    let bytes = std::fs::read(&path)
        .map_err(|error| closed(&format!("composer.lock could not be read: {error}.")))?;
    let Ok(contents) = String::from_utf8(bytes) else {
        // json_decode refuses text that is not UTF-8, which is COMPOSER_LOCK_INVALID.
        return Ok(Lock::default());
    };
    match molly_knowledge::composer_lock::summarize(&contents) {
        Ok(summary) => {
            let mut packages = std::collections::HashMap::new();
            for (name, version) in summary.packages {
                packages.insert(name, version);
            }
            Ok(Lock {
                packages,
                sha256: Some(summary.lock_hash),
            })
        }
        Err(_) => Ok(Lock::default()),
    }
}

/// `Workspace::resolve`, or `None` when PHP throws a `RuntimeException`.
fn resolve(workspace: &Path, path: &str) -> Option<std::path::PathBuf> {
    let allowed =
        Regex::new(r"^(?:app|routes|resources|tests)/[A-Za-z0-9_./-]+$").expect("path regex");
    if !allowed.is_match(path) {
        return None;
    }
    let mut absolute = workspace.to_path_buf();
    for segment in path.split('/') {
        if segment.is_empty() || segment.starts_with('.') {
            return None;
        }
        absolute.push(segment);
        if std::fs::symlink_metadata(&absolute).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return None;
        }
    }
    if absolute.exists() && !absolute.is_file() {
        return None;
    }
    Some(absolute)
}

/// `ProjectSeamGraph::target`: the contents of the contract's target file, or why they are unknown.
pub fn target(workspace: &Path, path: &str) -> Result<Target, SeamFailure> {
    let unreadable = Target {
        contents: None,
        sha256: None,
        reason: Some("unreadable".to_owned()),
    };
    let Some(absolute) = resolve(workspace, path) else {
        return Ok(unreadable);
    };
    if absolute.is_file()
        && absolute
            .metadata()
            .is_ok_and(|meta| meta.len() > MAX_FILE_BYTES)
    {
        return Ok(unreadable);
    }
    if !absolute.exists() {
        return Ok(Target {
            contents: None,
            sha256: None,
            reason: Some("missing".to_owned()),
        });
    }
    let contents = std::fs::read(&absolute)
        .map_err(|error| closed(&format!("{path} could not be read: {error}.")))?;
    if contents.len() as u64 > MAX_FILE_BYTES {
        return Ok(unreadable);
    }

    Ok(Target {
        sha256: Some(sha256_hex(&contents)),
        contents: Some(contents),
        reason: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("molly-graph-ws-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_lock_reads_the_last_version_and_the_file_hash() {
        let dir = temp("lock");
        assert!(read_lock(&dir).unwrap().sha256.is_none());
        std::fs::write(
            dir.join("composer.lock"),
            r#"{"packages":[{"name":"a/b","version":"v1.0.0"}],"packages-dev":[{"name":"a/b","version":"2.0.0"}]}"#,
        )
        .unwrap();
        let lock = read_lock(&dir).unwrap();
        assert_eq!(lock.packages["a/b"], "2.0.0");
        assert_eq!(lock.sha256.as_deref().map(str::len), Some(64));
        std::fs::write(dir.join("composer.lock"), "{nope").unwrap();
        let broken = read_lock(&dir).unwrap();
        assert!(broken.packages.is_empty() && broken.sha256.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_target_is_read_missing_or_unreadable() {
        let dir = temp("target");
        std::fs::create_dir_all(dir.join("app")).unwrap();
        std::fs::write(dir.join("app/A.php"), "<?php").unwrap();
        let read = target(&dir, "app/A.php").unwrap();
        assert_eq!(read.contents.as_deref(), Some(b"<?php".as_slice()));
        assert!(read.sha256.is_some() && read.reason.is_none());
        assert_eq!(
            target(&dir, "app/B.php").unwrap().reason.as_deref(),
            Some("missing")
        );
        assert_eq!(
            target(&dir, "../x.php").unwrap().reason.as_deref(),
            Some("unreadable")
        );
        assert_eq!(
            target(&dir, "app/.A.php").unwrap().reason.as_deref(),
            Some("unreadable")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
