//! A file of a run that is there and cannot be read is named on the pages, in the JSON and in
//! what `molly-core show` prints, with the reason and the place. `src/runs/tests.rs` has the
//! table of files and reasons.

mod support;

use std::path::Path;

use serde_json::{Value, json};
use support::dashboard::Dashboard;
use support::files::write_journal;
use support::secrets::finished;
use support::{Reply, Run, fake_ollama};

/// A finished run with a task and with evidence.
fn whole_run(name: &'static str) -> Run {
    let run = Run::new(name, &fake_ollama(vec![Reply::Hang]).url);
    let reply = json!({"response": "a reply"});
    write_journal(
        &run,
        &finished(&reply, "a diff", &json!({"outcome": "PASS"})),
    );
    std::fs::copy(&run.task, run.state().join("task.json")).expect("task.json");
    let evidence = run.root.join("evidence").join(name);
    std::fs::create_dir_all(&evidence).expect("evidence");
    std::fs::write(evidence.join("pack.json"), r#"{"strategy":"the-pack"}"#).expect("pack");
    run
}

/// What is shown about a run: the list of runs, its page, and what `show` prints as text. The
/// JSON of `/api/runs/<id>` and of `show` is the same.
struct Shown {
    index: String,
    page: String,
    text: String,
    listed: Value,
    view: Value,
}

fn shown(run: &Run) -> Shown {
    let dashboard = Dashboard::start(&mut run.reader(&["serve"]));
    let body = |path: &str| {
        let answer = dashboard.get(path);
        assert!(answer.starts_with("HTTP/1.1 200 "), "{path}: {answer}");
        answer.split_once("\r\n\r\n").expect("a body").1.to_owned()
    };
    let name = run.run_id;
    let parsed = |text: &str| serde_json::from_str::<Value>(text).expect("json");
    let view = parsed(&body(&format!("/api/runs/{name}")));
    assert_eq!(run.view(), view);
    let text = run.reader(&["show", name]).output().expect("show");
    assert!(text.status.success());
    Shown {
        index: body("/"),
        page: body(&format!("/runs/{name}")),
        text: String::from_utf8(text.stdout).expect("text"),
        listed: parsed(&body("/api/runs"))[0].clone(),
        view,
    }
}

fn in_html(text: &str) -> String {
    text.replace('<', "&lt;").replace('>', "&gt;")
}

#[test]
fn a_run_with_readable_files_has_no_such_line() {
    let run = whole_run("readable");
    let shown = shown(&run);
    for text in [&shown.index, &shown.page, &shown.text] {
        assert!(!text.contains("Could not read"), "{text}");
    }
    assert_eq!(shown.listed["unreadable"], json!([]));
    assert_eq!(shown.view["unreadable"], json!([]));
    let _ = std::fs::remove_dir_all(&run.root);
}

/// The journal says how the run ended. The damaged task does not change that, and it does not
/// look like a run without a task either.
#[test]
fn a_damaged_task_is_named_and_the_status_stays() {
    let run = whole_run("damaged");
    let cut_off = r#"{"title":"Fix add so it re"#;
    std::fs::write(run.state().join("task.json"), cut_off).expect("task.json");
    let shown = shown(&run);
    let line = "Could not read: <state>/damaged/task.json (it cannot be parsed)";
    for html in [&shown.index, &shown.page] {
        assert!(html.contains(&in_html(line)), "{html}");
        assert!(
            html.contains("succeeded") && html.contains("PASS"),
            "{html}"
        );
    }
    let lines: Vec<&str> = shown.text.lines().collect();
    assert_eq!(lines[1].trim_start(), line, "{}", shown.text);
    let named = json!([{"file": "<state>/damaged/task.json", "why": "it cannot be parsed"}]);
    for json in [&shown.listed, &shown.view] {
        assert_eq!(json["unreadable"], named);
        assert_eq!(json["status"], "succeeded");
    }
    let _ = std::fs::remove_dir_all(&run.root);
}

/// The line has the size of a journal that is too large, and the place where a person finds it.
/// The evidence says how the run ended, but the dashboard does not guess from it.
#[test]
fn a_journal_that_is_too_large_is_named_with_its_size() {
    let run = whole_run("large");
    let evidence = run.root.join("evidence/large");
    std::fs::write(evidence.join("verdict.json"), r#"{"outcome":"PASS"}"#).expect("verdict");
    let journal = std::fs::OpenOptions::new()
        .append(true)
        .open(run.state().join("journal.jsonl"))
        .expect("journal");
    journal.set_len(5_000_000).expect("length");
    let shown = shown(&run);
    let why = "too large: 5000000 bytes, the limit is 4194304";
    let line = format!("Could not read: <state>/large/journal.jsonl ({why})");
    for html in [&shown.index, &shown.page] {
        assert!(html.contains(&in_html(&line)), "{html}");
        assert!(html.contains("journal_too_large"), "{html}");
        assert!(!html.contains("PASS"), "{html}");
        assert!(!html.contains("succeeded"), "{html}");
    }
    assert!(shown.text.contains(&line), "{}", shown.text);
    assert!(!shown.text.contains("PASS"), "{}", shown.text);
    for json in [&shown.listed, &shown.view] {
        assert_eq!(json["status"], "journal_too_large");
        assert_eq!(json["concluded"], false);
        assert_eq!(json["unreadable"][0]["why"], why);
    }
    let _ = std::fs::remove_dir_all(&run.root);
}

#[test]
fn two_files_are_on_one_line() {
    let run = whole_run("two");
    std::fs::write(run.state().join("task.json"), "null").expect("task.json");
    let link = run.root.join("evidence/two/pack.json");
    std::fs::rename(&link, run.root.join("outside.json")).expect("move");
    std::os::unix::fs::symlink(Path::new("../../outside.json"), &link).expect("link");
    let shown = shown(&run);
    let line = "Could not read: <state>/two/task.json (it cannot be parsed), <evidence>/two/pack.json (not a regular file)";
    assert!(shown.page.contains(&in_html(line)), "{}", shown.page);
    assert!(shown.text.contains(line), "{}", shown.text);
    // The list of runs does not read the evidence.
    assert_eq!(shown.listed["unreadable"].as_array().map(Vec::len), Some(1));
    for text in [&shown.page, &shown.text, &shown.view.to_string()] {
        assert!(!text.contains("the-pack"), "{text}");
    }
    let _ = std::fs::remove_dir_all(&run.root);
}
