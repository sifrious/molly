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

    // PHP resolves the root with `realpath`, so the paths it returns start with the real root
    // (on macOS `/var` is `/private/var`).
    std::fs::canonicalize(&dir).expect("real scratch dir")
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

// The root cases below are checked against `tests/pack_path_roots.tsv`, which
// `tests/pack_path_roots.php` produces by running PHP's `PackFiles::path`.

fn expand(template: &str, tmp: &std::path::Path, real: &std::path::Path, name: &str) -> String {
    template
        .replace("{REAL}", &real.to_string_lossy())
        .replace("{TMP}", &tmp.to_string_lossy())
        .replace("{NAME}", name)
}

fn shorten(text: &str, tmp: &std::path::Path, real: &std::path::Path) -> String {
    text.replace(&*real.to_string_lossy(), "{REAL}")
        .replace(&*tmp.to_string_lossy(), "{TMP}")
}

#[cfg(unix)]
#[test]
fn root_handling_matches_php_on_every_golden() {
    let name = format!("molly-seams-roots-{}", std::process::id());
    let tmp = std::env::temp_dir().join(&name);
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("sub")).expect("sub");
    std::fs::write(tmp.join("f.txt"), "x").expect("file");
    std::os::unix::fs::symlink(tmp.join("sub"), tmp.join("link-to-dir")).expect("link");
    std::os::unix::fs::symlink(tmp.join("nowhere"), tmp.join("broken-link")).expect("link");
    let real = std::fs::canonicalize(&tmp).expect("real");

    let goldens = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pack_path_roots.tsv"),
    )
    .expect("goldens");
    let mut checked = 0;
    for line in goldens.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        assert_eq!(fields.len(), 3, "{line:?}");
        let root = expand(fields[0], &tmp, &real, &name);
        let actual = match resolve_pack_path(std::path::Path::new(&root), fields[1]) {
            Ok(path) => shorten(&path.to_string_lossy(), &tmp, &real),
            Err(error) => format!("ERR:{}", shorten(&error.to_string(), &tmp, &real)),
        };
        assert_eq!(
            actual, fields[2],
            "root {:?} path {:?}",
            fields[0], fields[1]
        );
        checked += 1;
    }
    assert!(checked >= 15, "only {checked} root cases");
}
