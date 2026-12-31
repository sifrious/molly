//! MME-9531 and MME-10103: the opt-in Linear tracker, fed from the journal, against a fake
//! Linear. It posts comments and moves the issue between workflow states.
//!
//! Every run here has its own Molly home (`MOLLY_HOME`, set by `Run::new`) inside its temp
//! folder, so no test reads the account's settings or writes to its `task-ledgers`.

mod support;

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use serde_json::Value;
use support::{
    FIXED, Reply, Run, Team, WRONG, fake_linear, fake_linear_holding_first_comment,
    fake_linear_holding_first_request, fake_linear_with, fake_ollama, kill_9, wait_until,
};

const TOKEN: &str = "lin_api_TESTTOKEN0123456789abcdef";

/// The journal's status records, each as `[target, outcome, reason or state id]`.
fn statuses(run: &Run) -> Vec<[String; 3]> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    run.journal()
        .iter()
        .filter(|entry| entry["phase"] == "tracker_status")
        .map(|entry| {
            let detail = if entry["outcome"] == "applied" {
                format!("{} updated={}", text(&entry["state_id"]), entry["updated"])
            } else {
                text(&entry["reason"])
            };
            [text(&entry["target"]), text(&entry["outcome"]), detail]
        })
        .collect()
}

fn status(target: &str, outcome: &str, detail: &str) -> [String; 3] {
    [target, outcome, detail].map(str::to_owned)
}

fn moves(linear: &support::FakeLinear) -> Vec<String> {
    linear.moves.lock().expect("lock").clone()
}

fn state(linear: &support::FakeLinear) -> String {
    linear.state.lock().expect("lock").clone()
}

/// A second process for the same run folder, with the tracker at `url`.
fn again(run: &Run, ollama: &str, url: &str) -> Run {
    let mut later = Run::new(run.run_id, ollama);
    later.root = run.root.clone();
    later.with_tracker(url, TOKEN)
}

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
    run.env.retain(|(name, _)| name != "LINEAR_API_KEY");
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

    // Each verdict is posted as soon as it is journaled, not with the next command.
    let journal = run.journal();
    let posted_after: Vec<[&str; 2]> = journal
        .windows(2)
        .filter(|pair| pair[1]["phase"] == "tracker")
        .map(|pair| ["phase", "command"].map(|field| pair[0][field].as_str().unwrap_or_default()))
        .collect();
    assert_eq!(
        posted_after,
        [
            ["intent", "model_request"],
            ["result", "verify"],
            ["result", "verify"],
            ["result", "conclude"],
        ]
    );

    // The issue moved to In Progress when the run started and to In Review when it passed.
    // It is never moved to Done.
    assert_eq!(moves(&linear), ["state-in-progress", "state-in-review"]);
    assert_eq!(state(&linear), "state-in-review");
    assert_eq!(
        statuses(&run),
        [
            status("In Progress", "applied", "state-in-progress updated=true"),
            status("In Review", "applied", "state-in-review updated=true"),
        ]
    );
    let events = run.events();
    assert_eq!(
        events
            .iter()
            .filter(|event| *event == "tracker.status")
            .count(),
        2,
        "{events:?}"
    );

    // A finished run replays: nothing more is posted or moved.
    let calls = linear.calls.load(Ordering::SeqCst);
    let (code, replay) = run.once();
    assert_eq!(code, 0, "{replay}");
    assert_eq!(replay["replayed"], true);
    assert_eq!(linear.bodies().len(), 4);
    assert_eq!(moves(&linear).len(), 2);
    assert_eq!(
        linear.calls.load(Ordering::SeqCst),
        calls,
        "nothing pending, nothing sent"
    );
}

#[test]
fn a_failing_run_leaves_its_issue_in_progress() {
    let model = fake_ollama(vec![Reply::Answer(WRONG)]);
    let linear = fake_linear(false);
    let run = Run::new("tracker-failing", &model.url).with_tracker(&linear.url, TOKEN);
    let (code, summary) = run.once();
    assert_eq!(code, 1, "{summary}");
    assert_eq!(summary["verdict"], "FAIL");
    assert_eq!(moves(&linear), ["state-in-progress"]);
    assert_eq!(state(&linear), "state-in-progress");
    assert_eq!(
        statuses(&run),
        [status(
            "In Progress",
            "applied",
            "state-in-progress updated=true"
        )]
    );

    let calls = linear.calls.load(Ordering::SeqCst);
    let (code, _) = run.once();
    assert_eq!(code, 1);
    assert_eq!(
        linear.calls.load(Ordering::SeqCst),
        calls,
        "nothing pending"
    );
}

#[test]
fn a_team_without_in_review_leaves_the_issue_in_progress_and_replay_settles() {
    let mut team = Team::mme();
    team.states.retain(|(_, name, _)| *name != "In Review");
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let linear = fake_linear_with(team);
    let run = Run::new("tracker-no-review", &model.url).with_tracker(&linear.url, TOKEN);
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(moves(&linear), ["state-in-progress"], "never Done");
    assert_eq!(
        statuses(&run),
        [
            status("In Progress", "applied", "state-in-progress updated=true"),
            status("In Review", "skipped", "no_state"),
        ]
    );

    let calls = linear.calls.load(Ordering::SeqCst);
    let (code, replay) = run.once();
    assert_eq!(code, 0, "{replay}");
    assert_eq!(
        linear.calls.load(Ordering::SeqCst),
        calls,
        "a skip is recorded, so a replay does not ask again"
    );
}

#[test]
fn an_issue_already_in_progress_is_not_updated_again() {
    let mut team = Team::mme();
    team.start = "state-in-progress";
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let linear = fake_linear_with(team);
    let run = Run::new("tracker-already", &model.url).with_tracker(&linear.url, TOKEN);
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(moves(&linear), ["state-in-review"]);
    assert_eq!(
        statuses(&run),
        [
            status("In Progress", "applied", "state-in-progress updated=false"),
            status("In Review", "applied", "state-in-review updated=true"),
        ]
    );
}

#[test]
fn a_refused_status_change_never_changes_the_verdict_and_a_replay_finishes_it() {
    let mut team = Team::mme();
    team.refused_moves = usize::MAX;
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let refusing = fake_linear_with(team);
    let run = Run::new("tracker-refused-move", &model.url).with_tracker(&refusing.url, TOKEN);
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["verdict"], "PASS");
    assert_eq!(refusing.bodies().len(), 3, "the comments do not wait");
    assert!(moves(&refusing).is_empty());
    assert!(statuses(&run).is_empty());
    let failed: Vec<Value> = run
        .journal()
        .into_iter()
        .filter(|entry| entry["phase"] == "tracker_failed" && entry["step"] == "issue_update")
        .collect();
    assert!(!failed.is_empty());
    for entry in &failed {
        assert_eq!(entry["error"], "issueUpdate refused for <token>", "{entry}");
    }
    assert!(run.events().contains(&"tracker.failed".to_owned()));
    assert!(!all_state_text(&run).contains(TOKEN));

    // Only status changes are pending. The replay takes the lease, moves the issue to
    // In Review alone, and does not move it back to In Progress.
    let linear = fake_linear(false);
    let later = again(&run, &model.url, &linear.url);
    let (code, replay) = later.once();
    assert_eq!(code, 0, "{replay}");
    assert_eq!(replay["replayed"], true);
    assert!(
        linear.bodies().is_empty(),
        "every comment was posted already"
    );
    assert_eq!(moves(&linear), ["state-in-review"]);
    assert_eq!(
        statuses(&run),
        [
            status("In Review", "applied", "state-in-review updated=true"),
            status("In Progress", "skipped", "superseded"),
        ]
    );
    let calls = linear.calls.load(Ordering::SeqCst);
    let (code, _) = later.once();
    assert_eq!(code, 0);
    assert_eq!(
        linear.calls.load(Ordering::SeqCst),
        calls,
        "and then it stays settled"
    );
}

#[test]
fn a_status_change_lost_before_its_record_is_not_sent_twice() {
    // The first update lands, and the holder sees a 500: killed between update and record.
    let mut team = Team::mme();
    team.lose_first_move = true;
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let linear = fake_linear_with(team);
    let run = Run::new("tracker-lost-move", &model.url).with_tracker(&linear.url, TOKEN);
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert!(
        run.journal()
            .iter()
            .any(|entry| entry["phase"] == "tracker_failed" && entry["step"] == "issue_update")
    );
    // The next post finds the issue in progress and records it without a second update.
    assert_eq!(moves(&linear), ["state-in-progress", "state-in-review"]);
    assert_eq!(
        statuses(&run),
        [
            status("In Progress", "applied", "state-in-progress updated=false"),
            status("In Review", "applied", "state-in-review updated=true"),
        ]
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
    run.expire_lease();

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
    // The killed holder moved the issue to In Progress; the recovery does not do it again.
    assert_eq!(moves(&linear), ["state-in-progress", "state-in-review"]);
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
        .journal()
        .into_iter()
        .filter(|entry| entry["phase"] == "tracker_failed")
        .count();
    assert!(failed >= 1);
    assert!(run.events().contains(&"tracker.failed".to_owned()));
    assert!(!all_state_text(&run).contains(TOKEN));

    // Later it is reachable: a replay posts what was missed, and moves the issue straight
    // to In Review without passing through In Progress.
    let linear = fake_linear(false);
    let later = again(&run, &model.url, &linear.url);
    let (code, replay) = later.once();
    assert_eq!(code, 0, "{replay}");
    assert_eq!(linear.bodies().len(), 3);
    assert_eq!(moves(&linear), ["state-in-review"]);
    assert_eq!(
        statuses(&run),
        [
            status("In Review", "applied", "state-in-review updated=true"),
            status("In Progress", "skipped", "superseded"),
        ]
    );
}

fn refused_tracker_url(url: &str) -> (i32, String) {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = Run::new("tracker-bad-url", &model.url).with_tracker(url, TOKEN);
    let output = run.command().output().expect("runs");
    assert_eq!(model.hits(), 0, "the model must not be asked");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn a_rejected_tracker_url_fails_the_run_before_anything_starts() {
    let (code, stderr) = refused_tracker_url("http://tracker.example.invalid/graphql");
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("must be https"), "{stderr}");
}

#[test]
fn a_tracker_url_with_userinfo_says_userinfo_not_allowed() {
    let (code, stderr) = refused_tracker_url("https://user:pass@api.linear.app/graphql");
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("userinfo not allowed"), "{stderr}");
    assert!(!stderr.contains("must be https"), "{stderr}");
    let (code, stderr) = refused_tracker_url("http://localhost:1@10.0.0.45:9/graphql");
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("userinfo not allowed"), "{stderr}");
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
    run.expire_lease();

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

#[test]
fn posted_payloads_are_scrubbed_with_the_linear_codename_map() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let linear = fake_linear(false);
    let map = model_scratch("codename-map");
    // The private names are test fixtures, not real codenames.
    std::fs::write(&map, r#"{"z-codename-fixture":"public-run"}"#).expect("map");
    let mut run = Run::new("z-codename-fixture", &model.url).with_tracker(&linear.url, TOKEN);
    run.env.push((
        "MOLLY_SCRUB_MAP".to_owned(),
        map.to_string_lossy().into_owned(),
    ));
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    let bodies = linear.bodies();
    assert!(!bodies.is_empty(), "{bodies:#?}");
    for body in &bodies {
        assert!(
            !body.contains("z-codename-fixture"),
            "private name leaked: {body}"
        );
        assert!(body.contains("public-run"), "substitute missing: {body}");
    }
}

fn isolated_home(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let home =
        std::env::temp_dir().join(format!("molly-home-{label}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(home.join(".config/molly")).expect("home");
    home
}

/// The real RUSTUP_HOME and CARGO_HOME, so the sandbox profile can reach the Rust toolchain
/// when HOME is overridden to an isolated directory that has neither.
fn toolchain_homes() -> Vec<(String, String)> {
    let home = std::env::var_os("HOME").unwrap_or_default();
    let home = std::path::Path::new(&home);
    let real = |var: &str, suffix: &str| {
        std::env::var(var).unwrap_or_else(|_| home.join(suffix).to_string_lossy().into_owned())
    };
    vec![
        ("RUSTUP_HOME".to_owned(), real("RUSTUP_HOME", ".rustup")),
        ("CARGO_HOME".to_owned(), real("CARGO_HOME", ".cargo")),
    ]
}

#[cfg(unix)]
#[test]
fn a_default_scrub_map_that_is_not_a_readable_file_exits_2() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let linear = fake_linear(false);
    for kind in ["dir", "dangling"] {
        let home = isolated_home(kind);
        let path = home.join(".config/molly/linear-scrub.json");
        if kind == "dir" {
            std::fs::create_dir(&path).expect("map dir");
        } else {
            std::os::unix::fs::symlink(home.join(".config/molly/missing.json"), &path)
                .expect("symlink");
        }
        let mut run =
            Run::new("tracker-bad-default-map", &model.url).with_tracker(&linear.url, TOKEN);
        run.env
            .push(("HOME".to_owned(), home.to_string_lossy().into_owned()));
        let output = run
            .command()
            .env_remove("MOLLY_SCRUB_MAP")
            .output()
            .expect("runs");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{kind}: {stderr}");
        assert!(
            stderr.contains("not a readable file") || stderr.contains("cannot read scrub map"),
            "{kind}: {stderr}"
        );
        assert_eq!(model.hits(), 0, "{kind}");
        assert_eq!(linear.calls.load(Ordering::SeqCst), 0, "{kind}");
    }
}

#[test]
fn a_missing_default_scrub_map_warns_once_and_still_runs() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let linear = fake_linear(false);
    let home = isolated_home("missing-map");
    let mut run = Run::new("tracker-missing-map", &model.url).with_tracker(&linear.url, TOKEN);
    run.env
        .push(("HOME".to_owned(), home.to_string_lossy().into_owned()));
    run.env.extend(toolchain_homes());
    let output = run
        .command()
        .env_remove("MOLLY_SCRUB_MAP")
        .output()
        .expect("runs");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    let warnings = stderr.matches("tracker.warn").count();
    assert_eq!(warnings, 1, "{stderr}");
    assert!(stderr.contains("no Linear scrub map"), "{stderr}");
    assert!(!linear.bodies().is_empty());
}

#[cfg(unix)]
#[test]
fn a_finished_replay_with_nothing_pending_skips_the_lease() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let linear = fake_linear(false);
    let home = isolated_home("replay-nolease");
    let mut first = Run::new("tracker-replay-nolease", &model.url).with_tracker(&linear.url, TOKEN);
    first
        .env
        .push(("HOME".to_owned(), home.to_string_lossy().into_owned()));
    first.env.extend(toolchain_homes());
    let (code, summary) = first.once();
    assert_eq!(code, 0, "{summary}");
    let posted = linear.calls.load(Ordering::SeqCst);
    assert!(posted >= 2, "expected posts, got {posted}");
    assert_eq!(
        statuses(&first).len(),
        2,
        "every comment and status change is recorded"
    );

    let state = first.state();
    let mode = std::fs::metadata(&state).expect("stat").permissions();
    let mut ro = mode.clone();
    use std::os::unix::fs::PermissionsExt;
    ro.set_mode(0o555);
    std::fs::set_permissions(&state, ro).expect("chmod");

    let mut replay = Run::new("tracker-replay-nolease", &model.url);
    replay.root = first.root.clone();
    replay
        .env
        .push(("HOME".to_owned(), home.to_string_lossy().into_owned()));
    replay.env.extend(toolchain_homes());
    let replay = replay.with_tracker(&linear.url, TOKEN);
    let (code, summary) = replay.once();
    let _ = std::fs::set_permissions(&state, mode);
    assert_eq!(code, 0, "read-only replay must exit 0: {summary}");
    assert_eq!(
        linear.calls.load(Ordering::SeqCst),
        posted,
        "a fully posted replay must not post again"
    );
    assert!(summary["replayed"].as_bool().unwrap_or(false), "{summary}");
}

fn model_scratch(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let dir = std::env::temp_dir().join(format!("molly-{label}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    dir.join("linear-scrub.json")
}

#[cfg(unix)]
#[test]
fn a_stale_replay_exits_4_when_another_holder_took_over() {
    // Finish a run against an unreachable tracker so posts are still pending.
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let first_run = Run::new("tracker-stale-replay", &model.url)
        .with_tracker("http://127.0.0.1:1/graphql", TOKEN);
    let (code, summary) = first_run.once();
    assert_eq!(code, 0, "verdict is independent of the tracker: {summary}");

    let linear = fake_linear_holding_first_request();
    let mut replay = Run::new("tracker-stale-replay", &model.url);
    replay.root = first_run.root.clone();
    let replay = replay.with_tracker(&linear.url, TOKEN);
    let mut paused = replay.spawn();
    wait_until("the replay has reached Linear", || {
        linear.calls.load(Ordering::SeqCst) >= 1
    });
    let status = std::process::Command::new("kill")
        .args(["-STOP", &paused.id().to_string()])
        .status()
        .expect("SIGSTOP");
    assert!(status.success(), "SIGSTOP");
    first_run.expire_lease();

    let mut later = Run::new("tracker-stale-replay", &model.url);
    later.root = first_run.root.clone();
    let later = later.with_tracker(&linear.url, TOKEN);
    let (code, summary) = later.once();
    assert_eq!(code, 0, "{summary}");

    let status = std::process::Command::new("kill")
        .args(["-CONT", &paused.id().to_string()])
        .status()
        .expect("SIGCONT");
    assert!(status.success(), "SIGCONT");
    linear.release();
    let paused_code = paused.wait().expect("wait").code().unwrap_or(-1);
    assert_eq!(paused_code, 4, "a stale replay must exit 4, not 0");
}
