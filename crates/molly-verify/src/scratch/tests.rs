use std::os::unix::fs::PermissionsExt as _;

use super::*;

/// A directory under the temp directory of the test, removed when the test ends.
struct Root(PathBuf);

impl Root {
    fn new(label: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "molly-sweep-test-{label}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).expect("root");
        Self(path)
    }

    /// A scratch directory of this name that holds a file of a repository.
    fn scratch(&self, name: &str) {
        let dir = self.0.join(name);
        std::fs::create_dir_all(dir.join("repository")).expect("scratch");
        std::fs::write(dir.join("repository/.env"), "SECRET=sweep").expect("file");
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The id of a process that has ended and been waited for, so no process has it now.
fn ended_pid() -> u32 {
    let mut child = Command::new("true").spawn().expect("true");
    let pid = child.id();
    child.wait().expect("wait");
    pid
}

#[test]
fn the_name_of_a_scratch_directory_gives_its_process() {
    assert_eq!(owner_pid("molly-revision-42-1700"), Some(42));
    assert_eq!(owner_pid("molly-verify-42-1700"), Some(42));
    assert_eq!(owner_pid("molly-red-42-1700-2"), Some(42));
    for name in [
        "molly-revision-0-1700",
        "molly-revision-42",
        "molly-revision-42-x",
        "molly-revision-42-1700-2-3",
        "molly-revision-42-1700-",
        "molly-revision-42--1700",
        "molly-revision-4x-1700",
        "molly-revision-99999999999-1700",
        "molly-pack-42-1700",
        "molly-verify-42-1700.partial",
        "verify-42-1700",
    ] {
        assert_eq!(owner_pid(name), None, "{name}");
    }
}

#[test]
fn the_process_list_has_this_process_with_its_user() {
    let table = processes().expect("ps");
    assert!(table.contains_key(&std::process::id()));
}

#[test]
fn a_directory_of_an_ended_process_is_removed() {
    let root = Root::new("ended");
    let dead = ended_pid();
    let names = [
        format!("molly-revision-{dead}-1700-1"),
        format!("molly-verify-{dead}-1700"),
        format!("molly-red-{dead}-1700-2"),
    ];
    for name in &names {
        root.scratch(name);
    }

    sweep(&root.0);

    for name in &names {
        assert!(!root.0.join(name).exists(), "{name} is still there");
    }
}

#[test]
fn a_living_process_keeps_its_directory_and_other_names_stay() {
    let root = Root::new("living");
    let dead = ended_pid();
    let mut sleeper = Command::new("sleep").arg("600").spawn().expect("sleep");
    let living = sleeper.id();
    let me = std::process::id();

    let kept = [
        format!("molly-revision-{me}-1700"),
        format!("molly-verify-{living}-1700"),
        format!("molly-red-{living}-1700-3"),
        format!("molly-verify-{dead}-1700.partial"),
        format!("molly-verify-{dead}-x"),
        format!("molly-verify-{dead}-1-2-3"),
        format!("molly-verify-{dead}"),
        "molly-verify-0-1700".to_owned(),
        format!("molly-other-{dead}-1700"),
        format!("verify-{dead}-1700"),
    ];
    for name in &kept {
        root.scratch(name);
    }
    // A file of the right name, and a link of the right name that leads to a directory outside.
    let file = root.0.join(format!("molly-verify-{dead}-1700-1"));
    std::fs::write(&file, "not a directory").expect("file");
    let outside = root.0.join("outside");
    std::fs::create_dir_all(outside.join("keep")).expect("outside");
    let link = root.0.join(format!("molly-red-{dead}-1700-4"));
    std::os::unix::fs::symlink(&outside, &link).expect("link");

    sweep(&root.0);
    let _ = sleeper.kill();
    let _ = sleeper.wait();

    for name in &kept {
        assert!(root.0.join(name).is_dir(), "{name} was removed");
    }
    assert!(file.is_file(), "the file was removed");
    assert!(
        std::fs::symlink_metadata(&link).is_ok_and(|meta| meta.file_type().is_symlink()),
        "the link was removed"
    );
    assert!(outside.join("keep").is_dir(), "the link was followed");
}

#[test]
fn only_the_owner_can_read_a_scratch_directory_and_it_goes_away() {
    let scratch = Scratch::new("revision").expect("a directory");
    let path = scratch.path().to_owned();
    assert_eq!(
        path.metadata().expect("there").permissions().mode() & 0o777,
        0o700
    );
    std::fs::create_dir_all(path.join("repository")).expect("a directory in it");
    std::fs::write(path.join("repository/a"), "a").expect("a file");
    drop(scratch);
    assert!(!path.exists());
}
