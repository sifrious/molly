//! A run whose model writes secrets into its patch. Its evidence shows none of them. Its
//! journal has the exact reply and the exact diff, because the next process goes on from it.

mod support;

use std::path::Path;

use molly_verify::sha256_hex;
use serde_json::Value;
use support::secrets::{PASSWORD_VARIABLE, assert_clean, assert_raw, password, reply};
use support::{Reply, Run, fake_ollama, kill_9, wait_until};

fn knows_the_password(run: &mut Run) {
    run.env.push((PASSWORD_VARIABLE.to_owned(), password()));
}

/// Every file of the run's evidence is clean and has the digest that `bundle.sha256` gives.
fn assert_evidence_is_clean(run: &Run) {
    let bundle = run.root.join("evidence").join(run.run_id);
    let manifest = std::fs::read_to_string(bundle.join("bundle.sha256")).expect("bundle.sha256");
    assert!(manifest.contains("  candidate.diff\n"), "{manifest}");
    for line in manifest.lines() {
        let (digest, path) = line.split_once("  ").expect("digest and path");
        let bytes = std::fs::read(bundle.join(path)).expect(path);
        assert_eq!(digest, sha256_hex(&bytes), "{path}");
        assert_clean(&String::from_utf8_lossy(&bytes));
    }
    assert_eq!(files(&bundle), manifest.lines().count() + 1);
}

fn files(dir: &Path) -> usize {
    let entries = std::fs::read_dir(dir).expect("directory").flatten();
    entries
        .map(|entry| match entry.path() {
            path if path.is_dir() => files(&path),
            _ => 1,
        })
        .sum()
}

/// What the results of one command say under `name`, in order.
fn results(journal: &[Value], command: &str, name: &str) -> Vec<String> {
    journal
        .iter()
        .filter(|entry| entry["phase"] == "result" && entry["command"] == command)
        .map(|entry| entry["result"][name].as_str().expect(name).to_owned())
        .collect()
}

/// The digest of each prompt that was sent for `attempt`.
fn prompts(journal: &[Value], attempt: u64) -> Vec<&Value> {
    journal
        .iter()
        .filter(|entry| entry["phase"] == "intent" && entry["inputs"]["attempt"] == attempt)
        .filter(|entry| entry["command"] == "model_request")
        .map(|entry| &entry["inputs"]["prompt_sha256"])
        .collect()
}

#[test]
fn a_secret_in_the_patch_is_in_no_file_of_the_evidence() {
    let replies = [reply("a * b"), reply("a + b")];
    let model = fake_ollama(replies.map(Reply::Answer).to_vec());
    let mut run = Run::new("secret-patch", &model.url);
    knows_the_password(&mut run);
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_evidence_is_clean(&run);

    let journal = run.journal();
    assert_eq!(results(&journal, "model_request", "response"), replies);
    let diffs = results(&journal, "verify", "diff");
    assert_eq!(diffs.len(), 2);
    diffs.iter().for_each(|diff| assert_raw(diff));
}

/// The first process does not know the password and the second one does. What the run does
/// must not depend on that, so both ask for the repair with the same prompt.
#[test]
fn a_run_with_a_secret_in_its_first_patch_is_taken_over_as_if_it_had_none() {
    let model = fake_ollama(vec![
        Reply::Answer(reply("a * b")),
        Reply::Hang,
        Reply::Answer(reply("a + b")),
    ]);
    let mut run = Run::new("secret-resume", &model.url);
    let mut first = run.spawn();
    wait_until("the repair request", || model.hits() == 2);
    kill_9(&mut first);
    run.expire_lease();
    knows_the_password(&mut run);
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["attempts"], 2);
    assert_eq!(summary["resumed"], true);
    assert_evidence_is_clean(&run);

    let journal = run.journal();
    let repairs = prompts(&journal, 2);
    assert_eq!(repairs.len(), 2, "one for each process");
    assert_eq!(repairs[0], repairs[1]);
    let diffs = results(&journal, "verify", "diff");
    assert_eq!(diffs.len(), 2, "the first patch is not verified again");
    diffs.iter().for_each(|diff| assert_raw(diff));
}
