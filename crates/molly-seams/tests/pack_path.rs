//! `is_allowed_relative_path` and `resolve_pack_path` against `PackFiles::path` on main. The
//! allowed and refused lists were checked against PHP's regex (Dec 8, 2026).

use std::path::PathBuf;

use molly_seams::{SeamError, is_allowed_relative_path, resolve_pack_path};

const TRAVERSAL: &str = "Use a relative path without hidden segments or traversal.";
const SYMLINK: &str = "Instruction files cannot pass through symbolic links.";

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("molly-seams-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("packs/x")).expect("scratch dir");
    std::fs::write(dir.join("packs/x/pack.json"), "{}").expect("pack file");

    dir
}

#[test]
fn allowed_paths_match_php() {
    for path in [
        "packs/laravel-framework/pack.json",
        "a",
        "a.b",
        "a-b_c/d.e.f",
        "A9",
        "catalogue.json",
        "-/_",
    ] {
        assert!(is_allowed_relative_path(path), "{path:?} should be allowed");
    }
}

#[test]
fn refused_paths_match_php() {
    for path in [
        "", "/abs", "../x", "a/../b", "./a", ".hidden", "a//b", "a/", "a/.git/x", "a b", "a\\b",
        "é", "a..b", "a/b\n", "a.",
    ] {
        assert!(
            !is_allowed_relative_path(path),
            "{path:?} should be refused"
        );
    }
}

#[test]
fn resolves_inside_root() {
    let root = scratch("inside");
    assert_eq!(
        resolve_pack_path(&root, "packs/x/pack.json"),
        Ok(root.join("packs/x/pack.json"))
    );
    assert_eq!(
        resolve_pack_path(&root, "packs/missing.json"),
        Ok(root.join("packs/missing.json"))
    );
}

#[test]
fn refuses_traversal_with_php_error() {
    let root = scratch("traversal");
    for path in ["../x", "a/../b", ".hidden", ""] {
        assert_eq!(
            resolve_pack_path(&root, path),
            Err(SeamError::new("PATH_OUTSIDE_WORKSPACE", TRAVERSAL, path))
        );
    }
}

#[cfg(unix)]
#[test]
fn refuses_a_symlinked_directory() {
    let root = scratch("dirlink");
    std::os::unix::fs::symlink(root.join("packs"), root.join("link")).expect("symlink");
    assert_eq!(
        resolve_pack_path(&root, "link/x/pack.json"),
        Err(SeamError::new(
            "PATH_OUTSIDE_WORKSPACE",
            SYMLINK,
            "link/x/pack.json"
        ))
    );
}

#[cfg(unix)]
#[test]
fn refuses_a_symlinked_file() {
    let root = scratch("filelink");
    std::os::unix::fs::symlink(
        root.join("packs/x/pack.json"),
        root.join("packs/x/alias.json"),
    )
    .expect("symlink");
    assert_eq!(
        resolve_pack_path(&root, "packs/x/alias.json"),
        Err(SeamError::new(
            "PATH_OUTSIDE_WORKSPACE",
            SYMLINK,
            "packs/x/alias.json"
        ))
    );
}

#[cfg(unix)]
#[test]
fn refuses_a_dangling_symlink() {
    let root = scratch("dangling");
    std::os::unix::fs::symlink(root.join("nowhere"), root.join("packs/gone")).expect("symlink");
    assert_eq!(
        resolve_pack_path(&root, "packs/gone/pack.json"),
        Err(SeamError::new(
            "PATH_OUTSIDE_WORKSPACE",
            SYMLINK,
            "packs/gone/pack.json"
        ))
    );
}
