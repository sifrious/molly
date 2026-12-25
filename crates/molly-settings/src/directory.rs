//! Port of `src/Workspace/Directory.php`: directories and atomic file replacement that name the
//! path and the reason the system gave when they fail.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::Path;

use crate::CodedError;

/// The reason in an I/O error, such as `Permission denied`, without Rust's ` (os error 13)`.
#[must_use]
pub fn reason(error: &std::io::Error) -> String {
    let text = error.to_string();
    match text.rfind(" (os error ") {
        Some(position) => text.get(..position).unwrap_or(&text).to_owned(),
        None => text,
    }
}

/// PHP's `dirname()`: the part before the last `/`, `.` when there is none.
#[must_use]
pub fn dirname(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');

    match trimmed.rfind('/') {
        Some(0) => "/".to_owned(),
        Some(position) => trimmed.get(..position).unwrap_or(".").to_owned(),
        None => ".".to_owned(),
    }
}

/// PHP's `basename()`.
#[must_use]
pub fn basename(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');

    trimmed
        .rsplit_once('/')
        .map_or(trimmed, |(_, name)| name)
        .to_owned()
}

/// PHP's `is_writable()` for a file: whether this user can open it for writing.
#[must_use]
pub fn is_writable(path: &Path) -> bool {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => metadata.permissions().mode() & 0o222 != 0,
        Ok(_) => OpenOptions::new().write(true).open(path).is_ok(),
        Err(_) => false,
    }
}

/// `Directory::ensure($path, $mode)`.
///
/// # Errors
///
/// `DIRECTORY_UNWRITABLE` when the directory cannot be created.
pub fn ensure(path: &str, mode: u32) -> Result<(), CodedError> {
    if Path::new(path).is_dir() {
        return Ok(());
    }

    let made = DirBuilder::new().recursive(true).mode(mode).create(path);
    if made.is_ok() || Path::new(path).is_dir() {
        return Ok(());
    }
    let because = match &made {
        Err(error) => format!(" ({})", reason(error)),
        Ok(()) => String::new(),
    };

    Err(CodedError::new(format!(
        "DIRECTORY_UNWRITABLE: Molly could not create {path}{because}. Check free disk space and that the parent directory is writable."
    )))
}

/// A random lowercase hexadecimal suffix of `length` characters.
fn random_hex(length: usize) -> String {
    use std::hash::{BuildHasher as _, Hasher as _, RandomState};

    let mut text = String::new();
    while text.len() < length {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u64(u64::from(std::process::id()));
        text.push_str(&format!("{:016x}", hasher.finish()));
    }
    text.truncate(length);

    text
}

/// `Directory::replaceFile`: replace `path` through a new private file beside it. A failure
/// names `code`, the path and the reason, and leaves the original file as it was.
/// `before_rename` runs after the contents are on disk and may fail to cancel the replace.
///
/// # Errors
///
/// A [`CodedError`] starting with `code`, or the error `before_rename` returned.
pub fn replace_file(
    path: &str,
    contents: &[u8],
    code: &str,
    mode: u32,
    before_rename: Option<&dyn Fn() -> Result<(), CodedError>>,
) -> Result<(), CodedError> {
    let directory = dirname(path);
    let failed = |why: &str| {
        CodedError::new(format!(
            "{code}: Molly could not write {path} ({why}). Check free disk space and that {directory} is writable."
        ))
    };
    let temporary = format!("{directory}/.{}.molly-{}", basename(path), random_hex(12));

    let mut handle = match OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)
    {
        Ok(handle) => handle,
        Err(error) => {
            let why = reason(&error);

            return Err(failed(if why.is_empty() {
                "the directory is not writable"
            } else {
                &why
            }));
        }
    };

    let outcome = (|| {
        let written = handle.write_all(contents).and_then(|()| handle.flush());
        drop(handle);
        if let Err(error) = written {
            let why = reason(&error);

            return Err(failed(if why.is_empty() {
                "the disk accepted only part of the contents"
            } else {
                &why
            }));
        }
        let _ = fs::set_permissions(&temporary, fs::Permissions::from_mode(mode));
        if let Some(check) = before_rename {
            check()?;
        }

        fs::rename(&temporary, path).map_err(|error| {
            let why = reason(&error);

            failed(if why.is_empty() {
                "the new file could not be moved into place"
            } else {
                &why
            })
        })
    })();

    let leftover = Path::new(&temporary);
    if leftover.is_file() && !leftover.is_symlink() {
        let _ = fs::remove_file(leftover);
    }

    outcome
}

/// PHP's `realpath()`: the canonical path, or `None` when it does not exist.
#[must_use]
pub fn realpath(path: &str) -> Option<String> {
    fs::canonicalize(path)
        .ok()
        .map(|resolved| resolved.to_string_lossy().into_owned())
}

/// `Directory::molly($root, $relative)`: `<root>/.molly/<relative>` after checking each segment
/// that exists: none is a symbolic link, and none resolves outside the workspace. The checks
/// stop at the first segment that does not exist yet. Nothing is created.
///
/// # Errors
///
/// `WORKSPACE_INVALID` or `WORKSPACE_PATH_ESCAPE`.
pub fn molly(root: &str, relative: &str) -> Result<String, CodedError> {
    let root = root.replace('\\', "/").trim_end_matches('/').to_owned();
    let workspace = match realpath(&root) {
        Some(resolved) if Path::new(&resolved).is_dir() => resolved,
        _ => {
            return Err(CodedError::new(format!(
                "WORKSPACE_INVALID: {root} is not an existing directory. Pass --workspace with your Laravel project root."
            )));
        }
    };

    let relative = relative.trim_matches('/');
    let mut path = root.clone();
    for segment in std::iter::once(".molly").chain(relative.split('/')) {
        if segment.is_empty() {
            continue;
        }
        if segment == "." || segment == ".." {
            return Err(CodedError::new(format!(
                "WORKSPACE_PATH_ESCAPE: {root}/.molly/{relative} uses relative traversal. Molly keeps its files inside {workspace}."
            )));
        }

        path = format!("{path}/{segment}");
        if Path::new(&path).is_symlink() {
            let target = realpath(&path)
                .or_else(|| {
                    fs::read_link(&path)
                        .ok()
                        .map(|link| link.to_string_lossy().into_owned())
                })
                .filter(|target| !target.is_empty() && target != "0")
                .unwrap_or_else(|| "a missing target".to_owned());

            return Err(CodedError::new(format!(
                "WORKSPACE_PATH_ESCAPE: {path} is a symbolic link to {target}. Molly only writes real files and directories inside {workspace}. Replace the link with a real directory or file, then run the command again."
            )));
        }
        if !Path::new(&path).exists() {
            break;
        }
        let resolved = realpath(&path);
        if !resolved
            .as_deref()
            .is_some_and(|resolved| resolved.starts_with(&format!("{workspace}/")))
        {
            let shown = resolved.unwrap_or_else(|| "an unknown location".to_owned());

            return Err(CodedError::new(format!(
                "WORKSPACE_PATH_ESCAPE: {path} resolves to {shown}, outside {workspace}. Molly only writes inside the workspace."
            )));
        }
    }

    Ok(format!("{root}/.molly/{relative}")
        .trim_end_matches('/')
        .to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_the_os_error_suffix() {
        let error = std::io::Error::from_raw_os_error(13);
        assert_eq!(reason(&error), "Permission denied");
    }

    #[test]
    fn dirname_and_basename_follow_php() {
        assert_eq!(dirname("/a/b/c.json"), "/a/b");
        assert_eq!(dirname("/c.json"), "/");
        assert_eq!(dirname("c.json"), ".");
        assert_eq!(basename("/a/b/c.json"), "c.json");
        assert_eq!(basename("c.json"), "c.json");
    }

    #[test]
    fn molly_checks_every_existing_segment() {
        let root = std::env::temp_dir().join(format!("molly-directory-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join(".molly/tasks")).expect("folders");
        let root_text = root.to_string_lossy().into_owned();
        let real = realpath(&root_text).expect("real root");

        assert_eq!(
            molly(&root_text, "").as_deref(),
            Ok(format!("{root_text}/.molly").as_str())
        );
        assert_eq!(
            molly(&format!("{root_text}/"), "/tasks/a.json/").as_deref(),
            Ok(format!("{root_text}/.molly/tasks/a.json").as_str())
        );
        let traversal = molly(&root_text, "tasks/../x").expect_err("refused");
        assert!(
            traversal.0.starts_with("WORKSPACE_PATH_ESCAPE: "),
            "{}",
            traversal.0
        );
        assert!(
            traversal
                .0
                .ends_with(&format!("Molly keeps its files inside {real}.")),
            "{}",
            traversal.0
        );

        std::os::unix::fs::symlink("/etc/hosts", root.join(".molly/tasks/link.json"))
            .expect("link");
        let link = molly(&root_text, "tasks/link.json").expect_err("refused");
        assert!(
            link.0.contains("tasks/link.json is a symbolic link to "),
            "{}",
            link.0
        );

        let missing = molly(&format!("{root_text}/nope"), "").expect_err("refused");
        assert!(
            missing.0.starts_with("WORKSPACE_INVALID: "),
            "{}",
            missing.0
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn random_suffix_has_the_requested_length() {
        let first = random_hex(12);
        assert_eq!(first.len(), 12);
        assert!(first.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(first, random_hex(12));
    }
}
