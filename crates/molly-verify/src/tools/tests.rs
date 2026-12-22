use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use std::os::unix::fs::MetadataExt as _;

use super::{ToolSettings, Tools, checked, found_dirs, path_dirs_of_settings};

struct Temp(PathBuf);

impl Temp {
    fn new(label: &str) -> Self {
        let dir = crate::scratch_dir(&format!("tools-{label}"));
        std::fs::create_dir_all(&dir).expect("dir");
        Self(std::fs::canonicalize(&dir).expect("real"))
    }

    /// A home folder for `checked` that holds none of the test's folders.
    fn home(&self) -> PathBuf {
        self.dir("account-home", 0o750)
    }

    fn dir(&self, name: &str, mode: u32) -> PathBuf {
        let dir = self.0.join(name);
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode)).expect("mode");
        dir
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn settings(dirs: &[&Path]) -> ToolSettings {
    ToolSettings {
        path_dirs: dirs.iter().map(|dir| dir.display().to_string()).collect(),
        state_root: None,
        fenced: Vec::new(),
    }
}

/// The user these tests run as: the owner of a directory they made.
fn me(temp: &Temp) -> u32 {
    std::fs::metadata(&temp.0).expect("temp").uid()
}

fn only(dirs: &[&Path]) -> Tools {
    Tools {
        path: dirs.iter().map(|dir| dir.to_path_buf()).collect(),
        reads: dirs.iter().map(|dir| dir.to_path_buf()).collect(),
    }
}

#[test]
fn no_entry_opens_nothing() {
    assert_eq!(
        checked(&ToolSettings::default(), &[], None, 0),
        Ok(Tools::default())
    );
}

#[test]
fn a_private_directory_outside_every_fence_is_taken() {
    let temp = Temp::new("ok");
    let tools = temp.dir("tools", 0o755);
    let workspace = temp.dir("workspace", 0o755);
    assert_eq!(
        checked(
            &settings(&[&tools]),
            &[&workspace],
            Some(&temp.home()),
            me(&temp)
        ),
        Ok(only(&[&tools]))
    );
}

#[test]
fn every_entry_that_could_open_too_much_is_refused() {
    let temp = Temp::new("refused");
    let workspace = temp.dir("workspace", 0o755);
    let state = temp.dir("state", 0o755);
    let open = temp.dir("open", 0o775);
    let inside = temp.dir("workspace/bin", 0o755);
    let in_state = temp.dir("state/bin", 0o755);
    let file = temp.0.join("file");
    std::fs::write(&file, "x").expect("file");
    let cases: Vec<(String, &str)> = vec![
        ("bin".to_owned(), "not an absolute path"),
        (format!("{}/../open", open.display()), "has . or .. in it"),
        (temp.0.join("missing").display().to_string(), "No such file"),
        (file.display().to_string(), "not a directory"),
        (open.display().to_string(), "writable by group or others"),
        (inside.display().to_string(), "is in or holds"),
        (in_state.display().to_string(), "is in or holds"),
        (temp.0.display().to_string(), "is in or holds"),
    ];
    let home = temp.dir("home", 0o755);
    let in_home = temp.dir("home/tools/bin", 0o755);
    let tool = in_home.join("tool");
    std::fs::write(&tool, "#!/bin/sh\n").expect("write");
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).expect("mode");
    assert_eq!(
        checked(&settings(&[&in_home]), &[], Some(&home), me(&temp)),
        Ok(Tools {
            path: vec![in_home.clone()],
            reads: vec![tool]
        })
    );
    assert!(
        checked(&settings(&[&temp.0]), &[], Some(&home), me(&temp))
            .expect_err("holds")
            .contains("holds the home directory")
    );
    for (entry, why) in cases {
        let settings = ToolSettings {
            path_dirs: vec![entry.clone()],
            state_root: Some(state.clone()),
            fenced: Vec::new(),
        };
        let error =
            checked(&settings, &[&workspace], Some(&temp.home()), me(&temp)).expect_err(&entry);
        assert!(
            error.starts_with(&format!("path_dirs_refused: {entry}: ")) && error.contains(why),
            "{entry}: {error}"
        );
    }
}

#[test]
fn the_settings_file_says_the_list_or_nothing() {
    assert_eq!(path_dirs_of_settings("{}"), Ok(Vec::new()));
    assert_eq!(
        path_dirs_of_settings(r#"{"verifier": {"path_dirs": ["/opt/tools/bin"]}}"#),
        Ok(vec!["/opt/tools/bin".to_owned()])
    );
    assert!(path_dirs_of_settings(r#"{"verifier": {"path_dirs": "/opt"}}"#).is_err());
    assert!(path_dirs_of_settings(r#"{"verifier": {"path_dirs": [1]}}"#).is_err());
    assert!(path_dirs_of_settings("not json").is_err());
}

#[test]
fn a_program_is_found_by_its_real_directory() {
    let (dirs, missing) = found_dirs(&["sh", "no-such-program-zq"]);
    assert_eq!(missing, ["no-such-program-zq"]);
    assert!(dirs.iter().any(|dir| dir.join("sh").is_file()), "{dirs:?}");
}

/// The reviewer's probe: `~/.ssh`, `~/Library` and `~/tools` were all taken.
#[test]
fn the_home_folders_children_its_keys_and_its_library_are_refused() {
    let temp = Temp::new("home-probe");
    let home = temp.dir("home", 0o750);
    let ssh = temp.dir("home/.ssh", 0o700);
    let ssh_inside = temp.dir("home/.ssh/bin", 0o700);
    let library = temp.dir("home/Library", 0o700);
    let tools = temp.dir("home/tools", 0o755);
    let support = temp.dir("home/Library/Application Support/Tool", 0o755);
    let refused = [
        (&ssh, "a direct child of the home directory"),
        (&ssh_inside, "under ~/.ssh"),
        (&library, "a direct child of the home directory"),
        (&tools, "a direct child of the home directory"),
        (&support, "not a directory named bin"),
    ];
    for (dir, why) in refused {
        let error = checked(&settings(&[dir]), &[], Some(&home), me(&temp)).expect_err(why);
        assert!(error.contains(why), "{}: {error}", dir.display());
    }

    // A bin directory in ~/Library opens its programs, not its logs or folders.
    let bin = temp.dir("home/Library/Application Support/Tool/bin", 0o755);
    let program = |name: &str, mode: u32| {
        let path = bin.join(name);
        std::fs::write(&path, "#!/bin/sh\n").expect("write");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("mode");
        path
    };
    let php85 = program("php85", 0o755);
    let log = program("access.log", 0o644);
    std::os::unix::fs::symlink(&php85, bin.join("php")).expect("link");
    std::os::unix::fs::symlink(&log, bin.join("log")).expect("link");
    temp.dir("home/Library/Application Support/Tool/bin/temp", 0o700);
    let tools = checked(&settings(&[&bin]), &[], Some(&home), me(&temp)).expect("taken");
    assert_eq!(tools.path, vec![bin.clone()]);
    assert_eq!(tools.reads, vec![bin.join("php"), php85.clone()]);

    let empty = temp.dir("home/Library/Other/bin", 0o755);
    assert!(
        checked(&settings(&[&empty]), &[], Some(&home), me(&temp))
            .expect_err("no program")
            .contains("holds no program")
    );
}

/// The reviewer's probe: `~/.config/gh`, `~/.claude/projects` and `~/mme/Journal` were opened
/// whole. Under the home folder only the programs directly in a folder are opened.
#[test]
fn a_folder_under_the_home_folder_opens_only_its_programs() {
    let temp = Temp::new("home-programs");
    let home = temp.dir("home", 0o750);
    for name in [
        "home/.config/gh",
        "home/.claude/projects",
        "home/mme/Journal",
    ] {
        let dir = temp.dir(name, 0o700);
        std::fs::write(dir.join("hosts.yml"), "token: secret\n").expect("write");
        temp.dir(&format!("{name}/sub"), 0o700);
        let error = checked(&settings(&[&dir]), &[], Some(&home), me(&temp)).expect_err(name);
        assert!(error.contains("holds no program"), "{name}: {error}");

        let program = dir.join("tool");
        std::fs::write(&program, "#!/bin/sh\n").expect("write");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).expect("mode");
        let tools = checked(&settings(&[&dir]), &[], Some(&home), me(&temp)).expect(name);
        assert_eq!(tools.reads, vec![program], "{name}");
        assert_eq!(tools.path, vec![dir.clone()], "{name}");
    }
}

#[test]
fn another_users_folder_or_an_open_folder_above_is_refused() {
    let temp = Temp::new("owner");
    let tools = temp.dir("tools", 0o755);
    assert!(
        checked(&settings(&[&tools]), &[], Some(&temp.home()), me(&temp) + 1)
            .expect_err("owner")
            .contains("owned by another user")
    );
    // Root's folders are taken.
    assert!(
        checked(
            &settings(&[Path::new("/usr/bin")]),
            &[],
            Some(&temp.home()),
            me(&temp) + 1
        )
        .is_ok()
    );

    let open = temp.dir("open", 0o777);
    let below = temp.dir("open/bin", 0o755);
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).expect("mode");
    let error =
        checked(&settings(&[&below]), &[], Some(&temp.home()), me(&temp)).expect_err("open above");
    assert!(error.contains("above it is writable"), "{error}");
}

#[test]
fn the_repository_a_run_started_from_is_fenced_too() {
    let temp = Temp::new("origin");
    let origin = temp.dir("origin", 0o755);
    let inside = temp.dir("origin/vendor/bin", 0o755);
    let mut fenced = settings(&[&inside]);
    fenced.fenced = vec![origin.clone()];
    assert!(
        checked(&fenced, &[], Some(&temp.home()), me(&temp))
            .expect_err("origin")
            .contains("is in or holds")
    );
    assert!(checked(&settings(&[&inside]), &[], Some(&temp.home()), me(&temp)).is_ok());
}

/// The reviewer's probe: with no home folder (`$HOME` unset or wrong, the user database
/// unreadable) an entry was opened whole. Now every entry is refused.
#[test]
fn without_the_home_folder_no_entry_is_taken() {
    let temp = Temp::new("nohome");
    let tools = temp.dir("tools", 0o755);
    let error = checked(&settings(&[&tools]), &[], None, me(&temp)).expect_err("no home");
    assert!(
        error.contains("cannot be read from the user database"),
        "{error}"
    );
    assert_eq!(
        checked(&ToolSettings::default(), &[], None, 0),
        Ok(Tools::default())
    );
}

#[test]
fn the_home_folder_is_the_user_databases() {
    let home = crate::account_home().expect("this account's home");
    assert!(home.is_absolute());
    assert!(home.is_dir(), "{}", home.display());
}
