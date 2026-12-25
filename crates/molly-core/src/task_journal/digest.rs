//! Port of `Workspace::resolve` and `DigestTaskFiles`: one digest for the files an approval
//! covers. Every failure reads as `None`, as `ReadDisplayStatus::digestNow` catches it.

use std::collections::BTreeMap;
use std::path::Path;

use molly_settings::sha256_hex;

use super::workspace_root;

/// `Workspace::resolve($path)`: the absolute path of a file below `app`, `routes`, `resources`
/// or `tests`, with no hidden segments and no symbolic links. `None` for any other path.
fn resolve(root: &str, path: &str) -> Option<String> {
    let rest = ["app/", "routes/", "resources/", "tests/"]
        .iter()
        .find_map(|prefix| path.strip_prefix(prefix))?;
    let allowed =
        |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'/' | b'-');
    if rest.is_empty() || !rest.bytes().all(allowed) {
        return None;
    }

    let mut absolute = root.to_owned();
    for segment in path.split('/') {
        if segment.is_empty() || segment.starts_with('.') {
            return None;
        }
        absolute.push('/');
        absolute.push_str(segment);
        if Path::new(&absolute).is_symlink() {
            return None;
        }
    }
    let location = Path::new(&absolute);
    if location.exists() && !location.is_file() {
        return None;
    }

    Some(absolute)
}

/// `DigestTaskFiles::handle($task)`: the SHA-256 of the test path and the editable paths, each
/// with the hash of its file, or `missing` for a file that is not there.
pub fn task_files_digest(workspace: &str, test_path: &str, paths: &[String]) -> Option<String> {
    let root = workspace_root(workspace).ok()?;

    let mut hashes: BTreeMap<&str, Option<String>> = BTreeMap::new();
    for path in std::iter::once(test_path).chain(paths.iter().map(String::as_str)) {
        let file = resolve(&root, path)?;
        let hash = if Path::new(&file).exists() {
            Some(sha256_hex(&std::fs::read(&file).ok()?))
        } else {
            None
        };
        hashes.insert(path, hash);
    }

    let mut text = String::new();
    for (path, hash) in hashes {
        text.push_str(path);
        text.push('\0');
        text.push_str(hash.as_deref().unwrap_or("missing"));
        text.push('\n');
    }

    Some(sha256_hex(text.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace(name: &str) -> String {
        let root = std::env::temp_dir().join(format!("molly-digest-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("app")).expect("app");
        std::fs::create_dir_all(root.join("tests")).expect("tests");
        root.canonicalize()
            .expect("real")
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn digests_the_sorted_paths_with_their_hashes() {
        let root = workspace("sorted");
        std::fs::write(format!("{root}/app/A.php"), "a").expect("write");
        std::fs::write(format!("{root}/tests/AaTest.php"), "t").expect("write");
        let digest = task_files_digest(
            &root,
            "tests/AaTest.php",
            &["app/A.php".to_owned(), "app/Gone.php".to_owned()],
        )
        .expect("digest");

        let expected = format!(
            "app/A.php\0{}\napp/Gone.php\0missing\ntests/AaTest.php\0{}\n",
            sha256_hex(b"a"),
            sha256_hex(b"t")
        );
        assert_eq!(digest, sha256_hex(expected.as_bytes()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_path_outside_the_task_area_has_no_digest() {
        let root = workspace("outside");
        assert!(task_files_digest(&root, "tests/T.php", &["config/app.php".to_owned()]).is_none());
        assert!(task_files_digest(&root, "tests/T.php", &["app/.hidden.php".to_owned()]).is_none());
        assert!(task_files_digest("/no/such/workspace", "tests/T.php", &[]).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}
