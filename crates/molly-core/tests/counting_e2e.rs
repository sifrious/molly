//! What the totals of a run count: every request that was sent, whatever the next process
//! does, and for a concluded run what its conclusion says.

mod support;

use std::net::TcpListener;

use molly_run::command::Command;
use molly_run::entry;
use serde_json::{Value, json};
use support::files::{change_the_base, with_own_files};
use support::{FIXED, FakeOllama, Reply, Run, WRONG, fake_ollama, kill_9, wait_until};

/// The process is killed while the model works on its first request.
fn kill_during_the_first_request(run: &Run, model: &FakeOllama) {
    let mut first = run.spawn();
    wait_until("the first request", || model.hits() >= 1);
    kill_9(&mut first);
    run.expire_lease();
}

/// A file of the evidence bundle.
fn evidence(run: &Run, name: &str) -> Value {
    let file = run.root.join("evidence").join(run.run_id).join(name);
    serde_json::from_slice(&std::fs::read(file).expect(name)).expect("json")
}

/// The model is gone when the second process starts, so the request is not sent again. It
/// was sent all the same.
#[test]
fn a_lost_request_is_counted_when_the_next_process_cannot_load_the_model() {
    let model = fake_ollama(vec![Reply::Hang]);
    let mut run = Run::new("lost-no-model", &model.url);
    kill_during_the_first_request(&run, &model);
    let closed = TcpListener::bind("127.0.0.1:0").and_then(|listener| listener.local_addr());
    run.ollama = format!("http://{}", closed.expect("a port that nobody listens on"));

    let (code, summary) = run.once();
    assert_eq!(code, 3, "{summary}");
    assert_eq!(summary["verdict"], "NOT_RUN");
    assert_eq!(summary["attempts"], 1);
    assert_eq!(summary["model_requests"], 1);
    // The second process asks Ollama for its models before it warms the model up (MME-9774).
    let blockers = evidence(&run, "verdict.json")["blockers"].clone();
    assert_eq!(blockers.as_array().map(Vec::len), Some(1), "{blockers}");
    assert!(
        blockers[0].as_str().is_some_and(|said| said
            .starts_with("model_unavailable: nothing answers at the address of --ollama (")),
        "{blockers}"
    );
    assert_eq!(summary["preflight"], json!(["model_unavailable"]));
    let accounting = evidence(&run, "accounting.json");
    assert_eq!(accounting["totals"]["model_requests"], 1);
    assert_eq!(accounting["totals"]["interrupted_requests"], 1);
    assert_eq!(accounting["attempts"][0]["outcome"], "interrupted");
    let lost = |event: &String| event == "model.request_interrupted";
    assert_eq!(run.events().iter().filter(|event| lost(event)).count(), 1);

    let before = run.journal();
    let (code, replay) = run.once();
    assert_eq!(code, 3, "{replay}");
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["model_requests"], 1);
    assert_eq!(run.journal(), before, "a third process changes nothing");
    assert_eq!(model.hits(), 1);
}

#[test]
fn a_lost_request_is_counted_when_the_next_process_has_another_prompt() {
    let model = fake_ollama(vec![Reply::Hang, Reply::Answer(FIXED)]);
    let run = with_own_files(Run::new("lost-other-prompt", &model.url));
    kill_during_the_first_request(&run, &model);
    change_the_base(&run);

    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["attempts"], 1);
    assert_eq!(summary["model_requests"], 2, "the lost one and the new one");
    let accounting = evidence(&run, "accounting.json");
    assert_eq!(accounting["totals"]["interrupted_requests"], 1);
    let requests = &accounting["attempts"];
    assert_eq!(requests[0]["outcome"], "interrupted");
    assert_eq!(requests[1]["verdict"], "PASS");
    assert_ne!(requests[0]["prompt_sha256"], requests[1]["prompt_sha256"]);
}

/// An earlier version counted `attempts` differently for some runs that were resumed. The
/// number in the conclusion is what the run ended with, so replaying does not count again.
#[test]
fn a_concluded_run_keeps_the_attempts_in_its_conclusion() {
    let model = fake_ollama(vec![Reply::Answer(WRONG), Reply::Answer(FIXED)]);
    let run = Run::new("kept-attempts", &model.url);
    let (code, summary) = run.once();
    assert_eq!((code, &summary["attempts"]), (0, &json!(2)), "{summary}");

    let mut entries = run.journal();
    let last = entries.pop().expect("entry");
    let mut result = last["result"].clone();
    result["attempts"] = json!(1);
    entries.push(entry::seal(
        entry::result(&Command::Conclude, &result),
        entries.len(),
        last["epoch"].as_u64().expect("epoch"),
        last["at_ms"].as_u64().expect("at_ms"),
        last["prev_sha256"].as_str().expect("prev_sha256"),
    ));
    let journal: String = entries.iter().map(|entry| format!("{entry}\n")).collect();
    std::fs::write(run.state().join("journal.jsonl"), &journal).expect("journal");

    let (code, replay) = run.once();
    assert_eq!((code, &replay["attempts"]), (0, &json!(1)), "{replay}");
    assert_eq!(replay["model_requests"], 2);
    assert_eq!(run.view()["result"]["attempts"], 1);
    let after = std::fs::read_to_string(run.state().join("journal.jsonl")).expect("journal");
    assert_eq!(after, journal, "replaying changes nothing");
}
