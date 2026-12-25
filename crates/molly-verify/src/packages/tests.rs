use std::fs;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
use std::process::Command;

use super::*;

/// A directory that is removed at the end of a test.
struct Dir(PathBuf);

impl Dir {
    fn new(label: &str) -> Self {
        let dir = crate::scratch_dir(label);
        fs::create_dir_all(&dir).expect("create the directory");
        Self(dir)
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().expect("a parent")).expect("create a directory");
        fs::write(path, text).expect("write a file");
    }

    /// Every entry below `path`, without following a link.
    fn entries(&self, path: &str) -> Vec<String> {
        let mut found = Vec::new();
        let mut open = vec![self.0.join(path)];
        while let Some(dir) = open.pop() {
            for entry in fs::read_dir(&dir).expect("read a directory") {
                let entry = entry.expect("an entry");
                if entry.file_type().expect("a type").is_dir() {
                    open.push(entry.path());
                }
                let inside = entry.path();
                let inside = inside.strip_prefix(self.0.join(path)).expect("inside");
                found.push(inside.display().to_string());
            }
        }
        found.sort();
        found
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn only_a_file_with_exactly_this_name_is_a_dotenv_file() {
    assert!(is_dotenv(OsStr::new(".env")));
    for name in [".env.example", ".env.testing", ".envrc", "env", "a.env", ""] {
        assert!(!is_dotenv(OsStr::new(name)), "{name}");
    }
}

#[test]
fn the_copy_has_every_file_with_its_bytes_and_its_mode() {
    let dir = Dir::new("vendor-copy");
    dir.write("vendor/autoload.php", "<?php // \u{e4}\r\n");
    dir.write("vendor/bin/pest", "#!/usr/bin/env php\n");
    dir.write("vendor/a/b/target/c.php", "c");
    dir.write("vendor/a/b/.env.example", "KEY=");
    dir.write("vendor/a/b/.env/notes.md", "a directory");
    dir.write("vendor/a/b/.gitignore", "x");
    fs::create_dir_all(dir.0.join("vendor/a/empty")).expect("create a directory");
    let program = dir.0.join("vendor/bin/pest");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("set the mode");

    let left_out = copy_vendor(&dir.0.join("vendor"), &dir.0.join("new/vendor"));

    assert_eq!(left_out.expect("a copy"), Vec::<PathBuf>::new());
    assert_eq!(dir.entries("new/vendor"), dir.entries("vendor"));
    for file in ["autoload.php", "bin/pest", "a/b/target/c.php"] {
        let copy = dir.0.join("new/vendor").join(file);
        let original = dir.0.join("vendor").join(file);
        assert_eq!(
            fs::read(&copy).expect("copy"),
            fs::read(&original).expect("original")
        );
        let mode = |path: &Path| fs::metadata(path).expect("metadata").mode();
        assert_eq!(mode(&copy), mode(&original), "{file}");
        let inode = |path: &Path| fs::metadata(path).expect("metadata").ino();
        assert_ne!(
            inode(&copy),
            inode(&original),
            "{file} is a file of its own"
        );
    }
}

/// A link can lead out of `vendor/`, an `.env` file holds secrets, and a package that
/// Composer installed from its source is a repository of its own.
#[test]
fn links_dotenv_files_and_git_entries_are_left_out_and_named() {
    let dir = Dir::new("vendor-left-out");
    for file in [
        "outside/secret",
        "vendor/a/keep.php",
        "vendor/a/.env",
        "vendor/a/.git/HEAD",
        "vendor/b/.git",
        "vendor/c/.GIT/config",
        "vendor/z.php",
    ] {
        dir.write(file, "x");
    }
    symlink("../outside", dir.0.join("vendor/linked")).expect("a link to a directory");
    symlink("z.php", dir.0.join("vendor/a/link.php")).expect("a link to a file");
    symlink("nowhere", dir.0.join("vendor/a/broken")).expect("a broken link");
    symlink("keep.php", dir.0.join("vendor/b/.env")).expect("a link with a special name");

    let left_out = copy_vendor(&dir.0.join("vendor"), &dir.0.join("copy")).expect("a copy");

    let expected = [
        "a/.env",
        "a/.git",
        "a/broken",
        "a/link.php",
        "b/.env",
        "b/.git",
        "c/.GIT",
        "linked",
    ];
    assert_eq!(left_out, expected.map(PathBuf::from));
    assert_eq!(dir.entries("copy"), ["a", "a/keep.php", "b", "c", "z.php"]);
}

/// Opening a pipe waits until somebody writes into it.
#[test]
fn an_entry_that_is_no_file_is_left_out_and_not_opened() {
    let dir = Dir::new("vendor-pipe");
    dir.write("vendor/a.php", "x");
    let made = Command::new("mkfifo")
        .arg(dir.0.join("vendor/pipe"))
        .status()
        .expect("mkfifo runs");
    assert!(made.success());

    let left_out = copy_vendor(&dir.0.join("vendor"), &dir.0.join("copy")).expect("a copy");

    assert_eq!(left_out, [PathBuf::from("pipe")]);
    assert_eq!(dir.entries("copy"), ["a.php"]);
}

#[test]
fn a_vendor_that_is_no_directory_is_an_error_and_nothing_is_copied() {
    let dir = Dir::new("vendor-missing");
    dir.write("real/a.php", "x");
    dir.write("file", "x");
    symlink("real", dir.0.join("linked")).expect("a link");
    for from in ["missing", "file", "linked"] {
        assert!(
            copy_vendor(&dir.0.join(from), &dir.0.join("copy")).is_err(),
            "{from}"
        );
        assert!(!dir.0.join("copy").exists(), "{from}");
    }
}

/// A repository can have its `vendor/` in Git. Then the checkout has the files already.
#[test]
fn a_file_that_is_there_already_is_written_again() {
    let dir = Dir::new("vendor-twice");
    dir.write("vendor/a.php", "new");
    dir.write("copy/a.php", "old and longer");
    dir.write("copy/b.php", "stays");
    copy_vendor(&dir.0.join("vendor"), &dir.0.join("copy")).expect("a copy");
    assert_eq!(fs::read(dir.0.join("copy/a.php")).expect("a file"), b"new");
    assert_eq!(dir.entries("copy"), ["a.php", "b.php"]);
}

/// What Composer writes into `vendor/composer/autoload_files.php` for these lines.
fn autoload_files(lines: &[&str]) -> String {
    let mut text = "<?php\n\n// autoload_files.php @generated by Composer\n\n$vendorDir = dirname(__DIR__);\n$baseDir = dirname($vendorDir);\n\nreturn array(\n".to_owned();
    for (n, line) in lines.iter().enumerate() {
        text.push_str(&format!("    'hash{n}' => {line},\n"));
    }
    text.push_str(");\n");
    text
}

/// A project whose packages of a path repository are links in `vendor/`, and a copy of it.
/// Each entry of `packages` is the entry of `installed.json`.
fn linked_project(label: &str, packages: serde_json::Value, files: &[&str]) -> Dir {
    let dir = Dir::new(label);
    for package in ["linked", "provider", "helpers", "assets", "based"] {
        dir.write(&format!("packages/{package}/src/A.php"), "<?php");
        let link = dir.0.join("vendor/acme").join(package);
        fs::create_dir_all(link.parent().expect("a parent")).expect("mkdir");
        symlink(format!("../../packages/{package}"), link).expect("a link");
    }
    dir.write("vendor/acme/tool/src/Tool.php", "<?php");
    let list = serde_json::json!({"packages": packages, "dev": true});
    dir.write("vendor/composer/installed.json", &list.to_string());
    dir.write("vendor/composer/autoload_files.php", &autoload_files(files));
    copy_vendor(&dir.0.join("vendor"), &dir.0.join("copy/vendor")).expect("a copy");
    dir
}

/// The name, whether it is linked, and what loads it, of each package that the copy leaves out.
fn summed(left_out: &[LeftOut]) -> Vec<(&str, bool, Vec<&str>)> {
    left_out
        .iter()
        .map(|package| {
            (
                package.name.as_str(),
                package.linked,
                package.loaded_by.clone(),
            )
        })
        .collect()
}

/// MME-9774: the tests need a package of a path repository when its classes are autoloaded, when
/// it has a Laravel provider, or when `autoload_files.php` includes one of its files.
#[test]
fn a_linked_package_is_needed_when_something_loads_it_at_the_start() {
    let packages = serde_json::json!([
        {"name": "acme/tool", "install-path": "../acme/tool", "autoload": {"psr-4": {"Acme\\Tool\\": "src/"}}},
        {"name": "acme/linked", "install-path": "../acme/linked", "dist": {"type": "path"},
         "autoload": {"psr-4": {"Acme\\Linked\\": "src/"}},
         "extra": {"laravel": {"providers": ["Acme\\Linked\\LinkedServiceProvider"]}}},
        {"name": "acme/provider", "install-path": "../acme/provider", "autoload": {"psr-4": {}},
         "extra": {"laravel": {"providers": ["Acme\\Provider\\ServiceProvider"]}}},
        {"name": "acme/helpers", "install-path": "../acme/helpers"},
        {"name": "acme/based", "install-path": "../acme/based"},
        {"name": "acme/assets", "install-path": "../acme/assets", "autoload": {"psr-4": {}, "classmap": []}},
        {"name": "acme/meta", "install-path": null, "autoload": {"files": ["x.php"]}},
    ]);
    let dir = linked_project(
        "vendor-linked-needed",
        packages,
        &[
            "$vendorDir . '/acme/helpers/src/A.php'",
            "$baseDir . '/packages/based/src/A.php'",
            "$vendorDir . '/symfony/polyfill/bootstrap.php'",
        ],
    );

    let left_out = left_out_packages(&dir.0.join("vendor"), &dir.0.join("copy/vendor"));

    assert_eq!(
        summed(&left_out),
        [
            (
                "acme/linked",
                true,
                vec![LOADED_BY_AUTOLOAD, LOADED_BY_PROVIDER]
            ),
            ("acme/provider", true, vec![LOADED_BY_PROVIDER]),
            ("acme/helpers", true, vec![LOADED_BY_FILES]),
            ("acme/based", true, vec![LOADED_BY_FILES]),
            ("acme/assets", true, vec![]),
        ]
    );
    assert!(left_out[0].needed() && !left_out[4].needed());
}

/// The text names each package, what loads it, and the command that copies it.
#[test]
fn the_text_names_the_packages_and_the_command() {
    let linked = LeftOut {
        name: "acme/linked".to_owned(),
        directory: "acme/linked".to_owned(),
        linked: true,
        loaded_by: vec![LOADED_BY_AUTOLOAD, LOADED_BY_PROVIDER],
    };
    assert_eq!(
        left_out_message(&[&linked]),
        "acme/linked (vendor/acme/linked: autoload, Laravel provider). Each of these packages is a link in vendor/ to a Composer path repository, and the tests load it when they start. A copy of vendor/ leaves links out, so the tests would start without it. Install with COMPOSER_MIRROR_PATH_REPOS=1 composer install, so that Composer copies each package into vendor/."
    );
    let assets = LeftOut {
        name: "acme/assets".to_owned(),
        loaded_by: Vec::new(),
        ..linked.clone()
    };
    let warning = left_out_message(&[&assets]);
    assert!(
        warning.starts_with("acme/assets (vendor/acme/linked: nothing loads it). "),
        "{warning}"
    );
    assert!(!warning.contains("COMPOSER_MIRROR_PATH_REPOS"), "{warning}");
    let absent = LeftOut {
        linked: false,
        ..linked
    };
    assert!(left_out_message(&[&absent]).ends_with("Run composer install."));
}

/// A package that is not a link and not there is left out too, and a list without
/// `install-path` names the directory of each package by the name of the package.
#[test]
fn a_package_without_a_directory_is_left_out_and_not_linked() {
    let dir = Dir::new("vendor-absent");
    let list = serde_json::json!({"packages": [
        {"name": "acme/tool", "autoload": {"files": ["helpers.php"]}},
        {"name": "acme/there", "autoload": {"files": ["helpers.php"]}},
    ]});
    dir.write("vendor/composer/installed.json", &list.to_string());
    dir.write("vendor/acme/there/helpers.php", "<?php");
    copy_vendor(&dir.0.join("vendor"), &dir.0.join("copy")).expect("a copy");

    let left_out = left_out_packages(&dir.0.join("vendor"), &dir.0.join("copy"));

    assert_eq!(
        summed(&left_out),
        [("acme/tool", false, vec![LOADED_BY_AUTOLOAD])]
    );
}

/// Nobody can say anything about packages without a list that can be read.
#[test]
fn without_a_list_no_package_is_left_out() {
    let dir = Dir::new("vendor-no-list");
    dir.write("vendor/a.php", "x");
    symlink("../packages/x", dir.0.join("vendor/linked")).expect("a link");
    assert_eq!(
        left_out_packages(&dir.0.join("vendor"), &dir.0.join("vendor")),
        []
    );
    dir.write(
        "vendor/composer/installed.json",
        "[{\"name\": \"composer 1\"}]",
    );
    assert_eq!(
        left_out_packages(&dir.0.join("vendor"), &dir.0.join("vendor")),
        []
    );
}
