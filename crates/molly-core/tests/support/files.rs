//! Runs whose files a test changes between two processes.

use std::path::Path;
use std::process::Command;

use molly_run::entry::seal;
use molly_verify::sha256_hex;
use serde_json::Value;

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

/// What [`asking_for_whole_files`] adds to the end of the fixture's task file.
const WHOLE_FILES: &str = ",\n  \"bounded_edit\": false\n}\n";

/// The text of a task file with `"bounded_edit": false` as its last key, and nothing else
/// changed.
pub fn opted_out(task: &str) -> String {
    let kept = task.trim_end().strip_suffix('}').expect("a JSON object");
    format!("{}{WHOLE_FILES}", kept.trim_end())
}

/// A run of its own copy of the fixture whose task says `"bounded_edit": false`, so the model is
/// asked for whole files, as every task was before exact edits were the default.
pub fn asking_for_whole_files(run: Run) -> Run {
    let run = with_own_files(run);
    let task = std::fs::read_to_string(&run.task).expect("task.json");
    std::fs::write(&run.task, opted_out(&task)).expect("task.json");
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

/// Give the run a journal with these entries, all from one process.
pub fn write_journal(run: &Run, bodies: &[Value]) {
    let mut text = String::new();
    let mut previous = String::new();
    for (seq, body) in bodies.iter().enumerate() {
        let line = seal(body.clone(), seq, 1, 1000 + seq as u64, &previous).to_string();
        previous = sha256_hex(line.as_bytes());
        text.push_str(&line);
        text.push('\n');
    }
    std::fs::create_dir_all(run.state()).expect("mkdir");
    std::fs::write(run.state().join("journal.jsonl"), text).expect("journal");
}
