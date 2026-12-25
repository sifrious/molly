//! The files that a copy leaves out are named by path in the journal and in the evidence. Their
//! content is in neither.

use molly_verify::git;

use super::commit::of_a_commit;
use super::*;

/// The value of the `.env` file of the repository. No entry of the journal and no file of the
/// evidence may hold it.
const SECRET: &str = "molly-9772-secret-value";

/// The evidence bundle that `process` writes when it concludes with `plan`.
fn bundle_of(process: &Process, plan: &Plan) -> Vec<(String, Vec<u8>)> {
    let conclusion = crate::next::Conclusion {
        verdict: json!({"outcome": "NOT_RUN", "blockers": []}),
        diff: String::new(),
    };
    crate::bundle::bundle(
        plan,
        process.journal.entries(),
        &conclusion,
        1,
        2,
        &testing::redactor(),
    )
}

/// The `run-state.json` of an evidence bundle.
fn run_state(files: &[(String, Vec<u8>)]) -> Value {
    let (_, bytes) = files
        .iter()
        .find(|(path, _)| path == "run-state.json")
        .expect("run-state.json");
    serde_json::from_slice(bytes).expect("json")
}

/// Assert that the secret is in no file of the evidence and in no entry of the journal.
fn assert_no_secret(process: &Process, files: &[(String, Vec<u8>)]) {
    for (path, bytes) in files {
        let text = String::from_utf8_lossy(bytes);
        assert!(!text.contains(SECRET), "{path} has the secret");
    }
    let journal = serde_json::to_string(process.journal.entries()).expect("journal");
    assert!(!journal.contains(SECRET), "the journal has the secret");
}

#[test]
fn a_directory_copy_names_the_env_file_it_leaves_out() {
    let dir = Dir::new("left-out-directory");
    let mut process = with_own_repository(&dir, "calc/.env");
    std::fs::write(dir.0.join("calc/.env"), format!("DB_PASSWORD={SECRET}\n")).expect("write");

    let (plan, _) = process.prepare();

    assert_eq!(process.journal.entries()[1]["left_out"], json!([".env"]));
    let files = bundle_of(&process, &plan);
    assert_eq!(run_state(&files)["left_out"], json!([".env"]));
    assert_no_secret(&process, &files);
}

#[test]
fn a_commit_names_the_env_file_it_leaves_out() {
    let dir = Dir::new("left-out-commit");
    let mut process = of_a_commit(&dir, "calc/.env", None);
    let repo = dir.0.join("calc");
    std::fs::write(repo.join(".env"), format!("DB_PASSWORD={SECRET}\n")).expect("write");
    git(&repo, &["add", "-f", ".env"]).expect("git add");
    let commit = ["-c", "user.name=p", "-c", "user.email=p@localhost"];
    let commit = [&commit[..], &["commit", "-q", "-m", "secret"]].concat();
    git(&repo, &commit).expect("git commit");
    let id = git(&repo, &["rev-parse", "HEAD"]).expect("an id");
    let task_path = dir.0.join("commit.json");
    let text = std::fs::read(&task_path).expect("task.json");
    let mut task: Value = serde_json::from_slice(&text).expect("json");
    task["revision"] = json!(id.trim());
    std::fs::write(&task_path, task.to_string()).expect("write");

    let (plan, _) = process.prepare();

    assert_eq!(process.journal.entries()[1]["left_out"], json!([".env"]));
    let files = bundle_of(&process, &plan);
    assert_eq!(run_state(&files)["left_out"], json!([".env"]));
    assert_no_secret(&process, &files);
}

#[test]
fn a_process_after_a_killed_one_names_the_files_the_first_left_out() {
    let dir = Dir::new("left-out-later");
    let mut first = with_own_repository(&dir, "calc/.env");
    std::fs::write(dir.0.join("calc/.env"), format!("DB_PASSWORD={SECRET}\n")).expect("write");
    let (plan, _) = first.prepare();
    // The first process is gone once the base is frozen. Releasing its lease stands for the
    // lease running out.
    first.lease.release().expect("release");

    let mut second = Process::new(&dir);
    second.options.task = first.options.task.clone();
    let (again, _) = second.prepare();

    assert_eq!(again.base, plan.base);
    let files = bundle_of(&second, &again);
    assert_eq!(run_state(&files)["left_out"], json!([".env"]));
    assert_no_secret(&second, &files);
}

#[test]
fn a_copy_that_leaves_nothing_out_records_no_list() {
    let dir = Dir::new("left-out-none");
    let mut process = with_own_repository(&dir, "calc/tests/arith.rs");

    let (plan, _) = process.prepare();

    assert!(process.journal.entries()[1].get("left_out").is_none());
    let files = bundle_of(&process, &plan);
    assert!(run_state(&files).get("left_out").is_none());
}
