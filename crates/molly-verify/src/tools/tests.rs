use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use super::{ToolSettings, checked, found_dirs, path_dirs_of_settings};

struct Temp(PathBuf);

impl Temp {
    fn new(label: &str) -> Self {
        let dir = crate::scratch_dir(&format!("tools-{label}"));
        std::fs::create_dir_all(&dir).expect("dir");
        Self(std::fs::canonicalize(&dir).expect("real"))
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
    }
}

#[test]
fn no_entry_opens_nothing() {
    assert_eq!(checked(&ToolSettings::default(), &[], &[]), Ok(Vec::new()));
}

#[test]
fn a_private_directory_outside_every_fence_is_taken() {
    let temp = Temp::new("ok");
    let tools = temp.dir("tools", 0o755);
    let workspace = temp.dir("workspace", 0o755);
    assert_eq!(
        checked(&settings(&[&tools]), &[&workspace], &[]),
        Ok(vec![tools.clone()])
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
    let in_home = temp.dir("home/tools", 0o755);
    let only_home = ToolSettings {
        path_dirs: vec![in_home.display().to_string()],
        state_root: None,
    };
    assert_eq!(
        checked(&only_home, &[], &[&home]),
        Ok(vec![in_home.clone()])
    );
    let holds_home = ToolSettings {
        path_dirs: vec![temp.0.display().to_string()],
        state_root: None,
    };
    assert!(
        checked(&holds_home, &[], &[&home])
            .expect_err("holds")
            .contains("holds the home directory")
    );
    for (entry, why) in cases {
        let settings = ToolSettings {
            path_dirs: vec![entry.clone()],
            state_root: Some(state.clone()),
        };
        let error = checked(&settings, &[&workspace], &[]).expect_err(&entry);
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
