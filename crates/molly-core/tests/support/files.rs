//! Runs whose files a test changes between two processes.

use std::path::Path;
use std::process::Command;

use super::{Run, fixtures};

pub fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to.parent().expect("parent")).expect("mkdir");
    let status = Command::new("cp").arg("-R").args([from, to]).status();
    assert!(status.expect("cp").success());
}

/// A run of its own copy of the fixture, so a test can change the files.
pub fn with_own_files(mut run: Run) -> Run {
    copy(&fixtures(), &run.root.join("m1"));
    run.task = run.root.join("m1/task.json");
    run
}

/// Somebody edits a file that the prompt shows, and the frozen copy of the base is gone. So
/// the next process freezes the base again and sends another prompt.
pub fn change_the_base(run: &Run) {
    std::fs::remove_dir_all(run.state().join("work/trusted-e1")).expect("the frozen base");
    let path = run.task.with_file_name("calc/src/lib.rs");
    let source = std::fs::read_to_string(&path).expect("lib.rs");
    std::fs::write(&path, format!("//! Changed.\n{source}")).expect("lib.rs");
}
