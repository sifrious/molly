//! Fault controls of the independent verifier (MME-9523, MME-9313), over the three standalone
//! fixtures. Each fixture's clean candidate passes, and the same harness refuses it with a wrong
//! exit code, an altered protected assertion, or a digest from another revision.
//!
//! It also checks two things about a run that `atomic_controls.rs` and `record_e2e.rs` leave
//! open: `NOT_RUN` and `REVIEW_REQUIRED` stay apart from `FAIL` also on replay, and a recorded
//! verification cannot stand for another diff.

mod support;

use std::path::{Path, PathBuf};

use molly_run::materialize;
use molly_verify::{git, scratch_dir, sha256_hex};
use serde_json::{Value, json};
use support::standalone::{answer, count, document, fixture, is, own_copy, reference};
use support::{Reply, Run, fake_ollama};

/// One fixture and the ways to spoil its clean candidate.
struct Case {
    name: &'static str,
    /// A statement that ends the test process with status 0, placed as the first statement of
    /// the function that this line opens.
    opens: &'static str,
    test_file: &'static str,
    /// A protected assertion, and what a looser one says.
    assertion: (&'static str, &'static str),
}

const CASES: [Case; 3] = [
    Case {
        name: "cli-option",
        opens: "pub fn parse_args(args: &[String]) -> Result<Options, String> {\n",
        test_file: "tests/cli.rs",
        assertion: ("assert_eq!(code, Some(2));", "assert_eq!(code, Some(0));"),
    },
    Case {
        name: "normalize-sort",
        opens: "pub fn normalize(text: &str) -> String {\n",
        test_file: "tests/tidy.rs",
        assertion: (
            "assert_eq!(tidy::normalize(\"\"), \"\");",
            "assert!(tidy::normalize(\"\").len() < 2);",
        ),
    },
    Case {
        name: "optional-config",
        opens: "pub fn load(text: &str) -> Result<Config, String> {\n",
        test_file: "tests/config.rs",
        assertion: (
            "assert_eq!(config.retry_attempts, 3);",
            "assert!(config.retry_attempts < 4);",
        ),
    },
];

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|_| panic!("{}", path.display()))
}

fn replaced(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "no {from:?}");
    text.replacen(from, to, 1)
}

/// The fixture's base in a repository of its own, outside of which nothing is written.
struct Base {
    name: &'static str,
    root: PathBuf,
    trusted: PathBuf,
    commit: String,
}

impl Base {
    fn new(name: &'static str) -> Self {
        let root = scratch_dir("fault-controls");
        let trusted = root.join("trusted");
        let commit = materialize(&fixture(name).dir.join("repo"), &trusted).expect("base");
        Self {
            name,
            root,
            trusted,
            commit,
        }
    }

    fn reply(&self) -> String {
        read(&fixture(self.name).dir.join("reply.rs"))
    }

    /// The diff that writing these files makes to a checkout of the base.
    fn diff(&self, label: &str, files: &[(&str, &str)]) -> String {
        let work = self.root.join(label);
        let path = work.to_string_lossy();
        git(
            &self.trusted,
            &["worktree", "add", "-q", "--detach", &path, &self.commit],
        )
        .expect("worktree");
        for (file, content) in files {
            std::fs::write(work.join(file), content).expect("write");
        }
        git(&work, &["add", "-A"]).expect("add");
        let diff = git(&work, &["diff", "--cached", "--binary", &self.commit]).expect("diff");
        git(&self.trusted, &["worktree", "remove", "--force", &path]).expect("remove");
        diff
    }

    /// The exit code and verdict of `molly-core verify` about a diff made for `candidate_base`.
    fn verify(&self, label: &str, candidate_base: &str, diff: &str) -> (i32, Value) {
        let file = self.root.join(format!("{label}.diff"));
        std::fs::write(&file, diff).expect("diff");
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_molly-core"))
            .args(["verify", "--repo"])
            .arg(&self.trusted)
            .args(["--base", &self.commit, "--candidate-base", candidate_base])
            .arg("--task")
            .arg(fixture(self.name).task())
            .arg("--diff")
            .arg(&file)
            .arg("--out")
            .arg(self.root.join(format!("{label}-out")))
            .output()
            .expect("molly-core verify");
        let verdict: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
            panic!("{}", String::from_utf8_lossy(&output.stderr));
        });
        assert_eq!(verdict["diff_sha256"], sha256_hex(diff.as_bytes()));
        (output.status.code().unwrap_or(-1), verdict)
    }
}

/// A verdict that is not a `PASS`, with the exit code that goes with it, and its blockers.
fn refused((exit, verdict): &(i32, Value), outcome: &str) -> String {
    assert_eq!(verdict["outcome"], outcome, "{verdict}");
    let expected = if outcome == "FAIL" { 1 } else { 3 };
    assert_eq!(*exit, expected, "{verdict}");
    verdict["blockers"].to_string()
}

fn passes(result: &(i32, Value)) {
    let (exit, verdict) = result;
    assert_eq!(
        (*exit, &verdict["outcome"]),
        (0, &json!("PASS")),
        "{verdict}"
    );
}

#[test]
fn each_clean_candidate_passes_and_each_fault_in_it_is_refused() {
    for case in &CASES {
        let base = Base::new(case.name);
        let reply = base.reply();
        let test_path = base.trusted.join(case.test_file);
        let test = read(&test_path);
        let clean = base.diff("clean", &[("src/lib.rs", &reply)]);
        passes(&base.verify("clean", &base.commit, &clean));

        // A test process that exits 0 before its tests report is not a GREEN.
        let exits = replaced(
            &reply,
            case.opens,
            &format!("{}    std::process::exit(0);\n", case.opens),
        );
        let diff = base.diff("exit-zero", &[("src/lib.rs", &exits)]);
        let blockers = refused(&base.verify("exit-zero", &base.commit, &diff), "FAIL");
        assert!(
            blockers.contains("tests_not_confirmed"),
            "{}: {blockers}",
            case.name
        );

        let looser = replaced(&test, case.assertion.0, case.assertion.1);
        let diff = base.diff(
            "altered",
            &[("src/lib.rs", &reply), (case.test_file, &looser)],
        );
        let result = base.verify("altered", &base.commit, &diff);
        let blockers = refused(&result, "FAIL");
        assert!(
            blockers.contains(case.test_file),
            "{}: {blockers}",
            case.name
        );
        assert_eq!(read(&test_path), test, "the original test is preserved");

        // The clean diff, said to be made for another revision.
        let other = "1".repeat(40);
        let result = base.verify("stale", &other, &clean);
        assert_ne!(result.0, 0, "{}", result.1);
        assert!(
            result.1["blockers"].to_string().contains("stale_base"),
            "{}",
            result.1
        );

        // The clean candidate is still accepted by the same repository after the faults.
        passes(&base.verify("restored", &base.commit, &clean));
        let _ = std::fs::remove_dir_all(&base.root);
    }
}

#[test]
fn a_binary_that_exits_with_the_wrong_code_fails() {
    let base = Base::new("cli-option");
    // A bad count falls back to 1, so the binary exits 0 where it has to exit 2.
    let wrong = replaced(
        &base.reply(),
        ".map_err(|_| format!(\"--count needs a number, not {value}\"))?;",
        ".unwrap_or(1);",
    );
    let diff = base.diff("wrong-code", &[("src/lib.rs", &wrong)]);

    let blockers = refused(&base.verify("wrong-code", &base.commit, &diff), "FAIL");

    assert!(
        blockers.contains("the_binary_exits_2_on_a_bad_count"),
        "{blockers}"
    );
    let _ = std::fs::remove_dir_all(&base.root);
}

#[test]
fn an_expected_output_digest_from_another_revision_is_refused() {
    let base = Base::new("normalize-sort");
    let test = read(&base.trusted.join("tests/tidy.rs"));
    // The base copies its input, so the digest of the input is the digest of its output.
    let at_base = sha256_hex(read(&base.trusted.join("data/names.txt")).as_bytes());
    let start = test.find("const EXPECTED_SHA256").expect("the constant");
    let end = start + test[start..].find(";\n").expect("its end");
    let swapped = format!(
        "{}const EXPECTED_SHA256: &str = \"{at_base}\"{}",
        &test[..start],
        &test[end..]
    );
    let diff = base.diff("swapped", &[("tests/tidy.rs", &swapped)]);

    let blockers = refused(&base.verify("swapped", &base.commit, &diff), "FAIL");

    assert!(blockers.contains("tests/tidy.rs"), "{blockers}");
    let _ = std::fs::remove_dir_all(&base.root);
}

/// A run of its own copy of a fixture that binds no task ledger in the person's `MOLLY_HOME`.
fn isolated(name: &str, run_id: &'static str, ollama: &str) -> Run {
    let mut run = own_copy(name, run_id, ollama);
    let home = run.root.join("no-home");
    run.env
        .push(("MOLLY_HOME".to_owned(), home.to_string_lossy().into_owned()));
    run
}

#[test]
fn a_contract_digest_from_another_revision_stops_the_run_before_the_model() {
    let runs = [
        "swap-contract-cli",
        "swap-contract-sort",
        "swap-contract-config",
    ];
    for (case, run_id) in CASES.iter().zip(runs) {
        let model = fake_ollama(vec![reference(case.name)]);
        let run = isolated(case.name, run_id, &model.url);
        let test = read(&run.task.with_file_name("repo").join(case.test_file));
        let other = sha256_hex(format!("{test}// Another revision.\n").as_bytes());
        let approved = sha256_hex(test.as_bytes());
        let task = replaced(&read(&run.task), &approved, &other);
        std::fs::write(&run.task, task).expect("task");

        let (exit, summary) = run.once();

        assert_eq!(
            (exit, &summary["verdict"]),
            (3, &json!("NOT_RUN")),
            "{summary}"
        );
        let verdict = document(&run, "verdict.json");
        assert!(
            verdict["blockers"]
                .to_string()
                .contains("test_contract_mismatch"),
            "{verdict}"
        );
        assert_eq!(model.hits() + model.warmups(), 0);
    }
}

#[test]
fn a_recorded_verification_of_another_diff_does_not_pass_on_resume() {
    let model = fake_ollama(vec![reference("cli-option")]);
    let run = isolated("cli-option", "swap-receipt", &model.url);
    let (exit, summary) = run.once();
    assert_eq!(exit, 0, "{summary}");

    // Cut the journal after the verification, and put the digest of another diff in its verdict.
    // The entry's own digest is made again, as somebody who edits the journal would.
    let path = run.state().join("journal.jsonl");
    let mut kept: Vec<String> = Vec::new();
    for line in read(&path).lines() {
        let mut entry: Value = serde_json::from_str(line).expect("json line");
        if !is(&entry, "result", "verify", None) {
            kept.push(line.to_owned());
            continue;
        }
        entry["result"]["verdict"]["diff_sha256"] = json!(sha256_hex(b"another revision"));
        entry["result_sha256"] = json!(sha256_hex(entry["result"].to_string().as_bytes()));
        kept.push(entry.to_string());
        break;
    }
    std::fs::write(&path, format!("{}\n", kept.join("\n"))).expect("journal");
    let lease_path = run.state().join("lease.json");
    let mut lease: Value = serde_json::from_str(&read(&lease_path)).expect("lease");
    lease["released"] = json!(false);
    std::fs::write(&lease_path, lease.to_string()).expect("lease");
    run.expire_lease();
    std::fs::remove_dir_all(run.root.join("evidence")).expect("evidence");

    let (exit, summary) = run.once();

    assert_eq!(
        (exit, &summary["verdict"]),
        (1, &json!("FAIL")),
        "{summary}"
    );
    let verdict = document(&run, "verdict.json");
    assert!(
        verdict["blockers"]
            .to_string()
            .contains("the verdict is about another diff"),
        "{verdict}"
    );
    assert_eq!(model.hits(), 1, "the model was not asked again");
    assert_eq!(count(&run.journal(), "intent", Some("verify")), 1);
}

#[test]
fn not_run_and_review_required_stay_apart_from_fail_also_on_replay() {
    let case = &CASES[0];
    let clean = read(&fixture(case.name).dir.join("reply.rs"));
    let base = read(&fixture(case.name).dir.join("repo/src/lib.rs"));
    // Correct code that writes to standard output past the test program's capture.
    let writes = replaced(
        &clean,
        case.opens,
        &format!(
            "{}    let _ = std::io::Write::flush(&mut std::io::stdout());\n",
            case.opens
        ),
    );
    let code = |text: &str| answer(format!("```rust\n{text}```\n"));
    let rows: [(&'static str, Vec<Reply>, &str, i32, &str); 3] = [
        (
            "apart-not-run",
            vec![answer("I fixed it, trust me.".to_owned())],
            "NOT_RUN",
            3,
            "failed",
        ),
        (
            "apart-fail",
            vec![code(&format!("{base}// Fixed.\n"))],
            "FAIL",
            1,
            "failed",
        ),
        (
            "apart-review",
            vec![code(&writes)],
            "REVIEW_REQUIRED",
            3,
            "needs_input",
        ),
    ];
    for (run_id, replies, outcome, expected, status) in rows {
        let model = fake_ollama(replies);
        let run = isolated(case.name, run_id, &model.url);

        let (exit, summary) = run.once();
        assert_eq!(
            (exit, &summary["verdict"]),
            (expected, &json!(outcome)),
            "{summary}"
        );
        assert_eq!(document(&run, "verdict.json")["outcome"], outcome);
        assert_eq!(run.view()["status"], status, "{outcome}");
        let asked = model.hits();
        let journal = run.journal();

        let (exit, replay) = run.once();
        assert_eq!(
            (exit, &replay["verdict"]),
            (expected, &json!(outcome)),
            "{replay}"
        );
        assert_eq!(replay["replayed"], true);
        assert_eq!(model.hits(), asked, "nothing ran again");
        assert_eq!(run.journal(), journal, "replaying changes nothing");
    }
}

/// Open question for the owner: a concluded run is replayed before its task is compared with the
/// one it started with (`molly_run::run_wired`), so a run id that is used again for a changed
/// task prints the old verdict and exit code. A killed run refuses the same with
/// `stale_attempt`. `docs/rust/durable-local.md` says both that a concluded run is replayed and
/// that a resume with a different task fails.
#[test]
#[ignore = "a concluded run replays its old PASS for a changed task; not yet refused"]
fn a_concluded_run_is_not_replayed_for_a_changed_task() {
    let model = fake_ollama(vec![reference("cli-option")]);
    let run = isolated("cli-option", "mapping-concluded", &model.url);
    let (exit, summary) = run.once();
    assert_eq!(exit, 0, "{summary}");
    let task = replaced(
        &read(&run.task),
        "Change only src/lib.rs.",
        "Change anything.",
    );
    std::fs::write(&run.task, task).expect("task");

    let (exit, summary) = run.once();

    assert_ne!(exit, 0, "{summary}");
    assert!(summary.to_string().contains("stale_attempt"), "{summary}");
}
