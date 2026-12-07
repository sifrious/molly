//! MME-9531: the opt-in Linear tracker, fed from the journal, against a fake Linear.

mod support;

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use support::{
    FIXED, Reply, Run, WRONG, fake_linear, fake_linear_holding_first_comment, fake_ollama, kill_9,
    wait_until,
};

const TOKEN: &str = "lin_api_TESTTOKEN0123456789abcdef";

fn all_state_text(run: &Run) -> String {
    let mut text = String::new();
    let mut stack = vec![run.root.clone()];
    while let Some(path) = stack.pop() {
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name == "work") {
                continue;
            }
            stack.extend(
                std::fs::read_dir(&path)
                    .expect("dir")
                    .flatten()
                    .map(|entry| entry.path()),
            );
        } else if let Ok(content) = std::fs::read_to_string(&path) {
            text.push_str(&content);
        }
    }
    text
}

#[test]
fn the_tracker_is_off_by_default_and_posts_nothing() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let linear = fake_linear(false);
    let run = Run::new("tracker-off", &model.url);
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(linear.calls.load(Ordering::SeqCst), 0);
    assert!(
        !run.events()
            .iter()
            .any(|event| event.starts_with("tracker."))
    );
}

#[test]
fn a_tracker_flag_without_a_token_is_refused_before_anything_runs() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let mut run =
        Run::new("tracker-no-token", &model.url).with_tracker("http://127.0.0.1:9/graphql", "x");
    run.env.clear();
    let output = run
        .command()
        .env_remove("LINEAR_API_KEY")
        .output()
        .expect("runs");
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("LINEAR_API_KEY"));
    assert_eq!(model.hits(), 0);
}

#[test]
fn it_posts_start_each_verdict_and_the_conclusion_once_with_evidence_and_digests() {
    let model = fake_ollama(vec![Reply::Answer(WRONG), Reply::Answer(FIXED)]);
    let linear = fake_linear(false);
    let run = Run::new("tracker-on", &model.url).with_tracker(&linear.url, TOKEN);
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");

    let bodies = linear.bodies();
    assert_eq!(bodies.len(), 4, "{bodies:#?}");
    assert!(bodies[0].contains("started"), "{}", bodies[0]);
    assert!(
        bodies[1].contains("attempt 1") && bodies[1].contains("**FAIL**"),
        "{}",
        bodies[1]
    );
    assert!(
        bodies[2].contains("attempt 2") && bodies[2].contains("**PASS**"),
        "{}",
        bodies[2]
    );
    assert!(
        bodies[3].contains("concluded") && bodies[3].contains("**PASS**"),
        "{}",
        bodies[3]
    );

    // The digest in the comment is the sha256 of the verdict file in the evidence bundle.
    let evidence = PathBuf::from(summary["evidence"].as_str().expect("evidence"));
    for (body, attempt) in [(&bodies[1], 1), (&bodies[2], 2)] {
        let file = std::fs::read(evidence.join(format!("verify/attempt-{attempt}/verdict.json")))
            .expect("verdict");
        assert!(
            body.contains(&molly_verify::sha256_hex(&file)),
            "digest for attempt {attempt}"
        );
        assert!(body.contains(&format!(
            "<evidence>/tracker-on/verify/attempt-{attempt}/verdict.json"
        )));
    }
    assert!(bodies[2].contains("add_returns_the_sum"));

    // The token went out as the Authorization header and nowhere else.
    assert!(
        linear
            .auth
            .lock()
            .expect("lock")
            .iter()
            .all(|value| value.eq_ignore_ascii_case(TOKEN))
    );
    assert!(
        !all_state_text(&run).contains(TOKEN),
        "the token leaked into state or evidence"
    );
    for body in &bodies {
        assert!(
            !body.contains("/Users/") && !body.contains("/var/folders") && !body.contains(TOKEN)
        );
    }

    // A finished run replays: nothing more is posted.
    let calls = linear.calls.load(Ordering::SeqCst);
    let (code, replay) = run.once();
    assert_eq!(code, 0, "{replay}");
    assert_eq!(replay["replayed"], true);
    assert_eq!(linear.bodies().len(), 4);
    assert_eq!(
        linear.calls.load(Ordering::SeqCst),
        calls,
        "nothing pending, nothing sent"
    );
}

#[test]
fn kill_9_and_recovery_never_double_post() {
    let model = fake_ollama(vec![Reply::Hang, Reply::Answer(FIXED)]);
    let linear = fake_linear(false);
    let run = Run::new("tracker-kill", &model.url).with_tracker(&linear.url, TOKEN);
    let mut child = run.spawn();
    wait_until("the start to be posted and the request sent", || {
        linear.bodies().len() == 1 && model.hits() >= 1
    });
    kill_9(&mut child);
    run.wait_for_lease_expiry();

    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    let bodies = linear.bodies();
    assert_eq!(
        bodies.len(),
        3,
        "started once, one verdict, one conclusion: {bodies:#?}"
    );
    assert_eq!(
        bodies
            .iter()
            .filter(|body| body.contains("started"))
            .count(),
        1
    );
    let ids: Vec<String> = linear
        .comments
        .lock()
        .expect("lock")
        .iter()
        .map(|(id, _)| id.clone())
        .collect();
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(ids.len(), unique.len());
}

#[test]
fn a_lost_response_is_retried_with_the_same_id_and_counted_once() {
    // The first comment lands, but the holder sees a 500: it was killed between post and record.
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let linear = fake_linear(true);
    let run = Run::new("tracker-lost-response", &model.url).with_tracker(&linear.url, TOKEN);
    let (code, summary) = run.once();
    assert_eq!(
        code, 0,
        "the verdict does not depend on the tracker: {summary}"
    );
    assert!(run.events().contains(&"tracker.failed".to_owned()));

    // The next replay retries the same ids; the server says "already exists"; that is posted.
    let (code, replay) = run.once();
    assert_eq!(code, 0, "{replay}");
    let bodies = linear.bodies();
    assert_eq!(bodies.len(), 3, "{bodies:#?}");
    let (code, _) = run.once();
    assert_eq!(code, 0);
    assert_eq!(linear.bodies().len(), 3, "and then it stays settled");
}

#[test]
fn an_unreachable_tracker_never_changes_the_verdict_and_is_retried_later() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run =
        Run::new("tracker-down", &model.url).with_tracker("http://127.0.0.1:1/graphql", TOKEN);
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["verdict"], "PASS");
    let failed = run
        .checkpoints()
        .into_iter()
        .filter(|line| line["event"] == "tracker.failed")
        .count();
    assert!(failed >= 1);
    assert!(!all_state_text(&run).contains(TOKEN));

    // Later it is reachable: a replay posts what was missed.
    let linear = fake_linear(false);
    let mut later = Run::new("tracker-down", &model.url);
    later.root = run.root.clone();
    let later = later.with_tracker(&linear.url, TOKEN);
    let (code, replay) = later.once();
    assert_eq!(code, 0, "{replay}");
    assert_eq!(linear.bodies().len(), 3);
}

#[test]
fn a_plain_http_non_loopback_tracker_url_is_never_contacted() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = Run::new("tracker-bad-url", &model.url)
        .with_tracker("http://tracker.example.invalid/graphql", TOKEN);
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    let failure = run
        .checkpoints()
        .into_iter()
        .find(|line| line["event"] == "tracker.failed")
        .expect("failed");
    assert!(
        failure["data"]["error"]
            .as_str()
            .expect("error")
            .contains("https")
    );
}

#[cfg(unix)]
#[test]
fn a_paused_holder_cannot_append_after_losing_the_lease() {
    // The first holder posts "started" and is paused before it can record that post.
    // Its lease expires, a second holder takes over and finishes the run. When the
    // first process resumes it must not append, or the journal chain is forked.
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let linear = fake_linear_holding_first_comment();
    let run = Run::new("tracker-lease-loss", &model.url).with_tracker(&linear.url, TOKEN);
    let mut first = run.spawn();
    wait_until("the start comment is accepted", || {
        !linear.bodies().is_empty()
    });
    let status = std::process::Command::new("kill")
        .args(["-STOP", &first.id().to_string()])
        .status()
        .expect("SIGSTOP");
    assert!(status.success(), "SIGSTOP");
    run.wait_for_lease_expiry();

    let mut later = Run::new("tracker-lease-loss", &model.url);
    later.root = run.root.clone();
    let later = later.with_tracker(&linear.url, TOKEN);
    let (code, summary) = later.once();
    assert_eq!(code, 0, "{summary}");
    let after_takeover =
        std::fs::read_to_string(run.state().join("journal.jsonl")).expect("journal");

    let status = std::process::Command::new("kill")
        .args(["-CONT", &first.id().to_string()])
        .status()
        .expect("SIGCONT");
    assert!(status.success(), "SIGCONT");
    linear.release();
    let first_code = first.wait().expect("wait").code().unwrap_or(-1);
    assert_eq!(
        first_code, 4,
        "the paused holder must exit foreign_lease rather than write"
    );
    let after_resume = std::fs::read_to_string(run.state().join("journal.jsonl")).expect("journal");
    assert_eq!(
        after_takeover, after_resume,
        "a stale holder must not append after a takeover"
    );
    let entries = run.journal();
    for (seq, entry) in entries.iter().enumerate() {
        assert_eq!(
            entry["seq"].as_u64(),
            Some(seq as u64),
            "sequence gap at {seq}: {entry}"
        );
    }
    assert!(
        entries
            .iter()
            .any(|entry| entry["phase"] == "tracker" && entry["subject"] == "started"),
        "the takeover still recorded the start post"
    );
}
