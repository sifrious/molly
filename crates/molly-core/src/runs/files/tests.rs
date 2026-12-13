use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

/// An empty directory that no other test uses.
fn scratch() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "molly-dash-files-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    dir
}

fn why(path: &Path, why: &str) -> Vec<Value> {
    vec![json!({"file": path.to_string_lossy(), "why": why})]
}

#[test]
fn a_regular_file_up_to_the_limit_is_allowed() {
    for (regular, bytes, limit, expected) in [
        (true, 0, 100, None),
        (true, 100, 100, None),
        (
            true,
            101,
            100,
            Some((
                ErrorKind::FileTooLarge,
                "too large: 101 bytes, the limit is 100",
            )),
        ),
        (
            false,
            0,
            100,
            Some((ErrorKind::InvalidInput, "not a regular file")),
        ),
        (
            false,
            101,
            100,
            Some((ErrorKind::InvalidInput, "not a regular file")),
        ),
    ] {
        let found = allowed(regular, bytes, limit)
            .err()
            .map(|error| (error.kind(), error.to_string()));
        let expected = expected.map(|(kind, why)| (kind, why.to_owned()));
        assert_eq!(found, expected, "{regular} {bytes} {limit}");
    }
}

#[test]
fn a_missing_file_is_not_noted() {
    let path = Path::new("/runs/a/task.json");
    assert_eq!(note(path, &Error::from(ErrorKind::NotFound)), None);
    let error = Error::new(ErrorKind::InvalidData, "it cannot be parsed");
    assert_eq!(
        note(path, &error),
        Some(json!({"file": "/runs/a/task.json", "why": "it cannot be parsed"}))
    );
}

#[test]
fn a_file_is_taken_or_named_with_the_reason() {
    let dir = scratch();
    let path = dir.join("task.json");
    let take_it = || {
        let mut unreadable = Vec::new();
        let taken = take(&path, object, &mut unreadable);
        (taken, unreadable)
    };
    assert_eq!(take_it(), (None, Vec::new()), "missing");

    std::fs::write(&path, r#"{"title":"A task"}"#).expect("write");
    assert_eq!(
        take_it(),
        (Some(json!({"title": "A task"})), Vec::new()),
        "readable"
    );

    std::fs::write(&path, r#"{"title":"A ta"#).expect("write");
    assert_eq!(
        take_it(),
        (None, why(&path, "it cannot be parsed")),
        "cut off"
    );

    let full = format!("{{}}{}", " ".repeat(1024 * 1024 - 2));
    std::fs::write(&path, &full).expect("write");
    assert_eq!(take_it(), (Some(json!({})), Vec::new()), "at the limit");
    std::fs::write(&path, full + " ").expect("write");
    assert_eq!(
        take_it(),
        (
            None,
            why(&path, "too large: 1048577 bytes, the limit is 1048576")
        ),
        "over the limit"
    );

    std::fs::remove_file(&path).expect("remove");
    std::fs::create_dir(&path).expect("directory");
    assert_eq!(
        take_it(),
        (None, why(&path, "not a regular file")),
        "a directory"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// A link could show any file of this machine.
#[test]
fn a_link_is_not_followed() {
    let dir = scratch();
    let (outside, link) = (dir.join("outside.json"), dir.join("pack.json"));
    std::fs::write(&outside, "{}").expect("write");
    for target in [&outside, &dir.join("nowhere")] {
        std::os::unix::fs::symlink(target, &link).expect("link");
        let mut unreadable = Vec::new();
        assert_eq!(take(&link, object, &mut unreadable), None);
        assert_eq!(unreadable, why(&link, "not a regular file"));
        assert!(check(&link, FILE_LIMIT).is_err());
        std::fs::remove_file(&link).expect("remove");
    }
    assert!(check(&outside, FILE_LIMIT).is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_that_may_not_be_opened_is_named() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = scratch();
    let path = dir.join("task.json");
    std::fs::write(&path, "{}").expect("write");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0)).expect("mode");
    // The superuser may open every file.
    if std::fs::read(&path).is_err() {
        let mut unreadable = Vec::new();
        assert_eq!(take(&path, object, &mut unreadable), None);
        let reason = Error::from_raw_os_error(13).to_string();
        assert_eq!(unreadable, why(&path, &reason));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A task and a pack are JSON objects. `null` is JSON too, and would look like an empty task.
#[test]
fn only_an_object_is_one() {
    assert_eq!(object(b" {\"a\": 1}\n"), Some(json!({"a": 1})));
    for bytes in ["", "{", "[]", "null", "\"text\"", "{} {}", "\u{0}\u{0}"] {
        assert_eq!(object(bytes.as_bytes()), None, "{bytes:?}");
    }
    assert_eq!(object(b"{\"a\": \"\xff\"}"), None);
}

/// `bundle.sha256` has a line for every file, with two spaces after the digest. The evidence of
/// a run always has files, so a list without one was cut off.
#[test]
fn a_manifest_is_read_whole_or_not_at_all() {
    assert_eq!(
        manifest(b"ab12  task.json\ncd34  verify/attempt-1/a  b.txt\n"),
        Some(vec![
            json!({"file": "task.json", "sha256": "ab12"}),
            json!({"file": "verify/attempt-1/a  b.txt", "sha256": "cd34"}),
        ])
    );
    for bytes in [
        &b""[..],
        b"ab12  task.json\ncd",
        b"ab12 task.json\n",
        b"a  \xff\n",
    ] {
        assert_eq!(manifest(bytes), None, "{bytes:?}");
    }
}
