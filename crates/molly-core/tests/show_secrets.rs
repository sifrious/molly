//! `molly-core show` and the dashboard print the first 2,000 bytes of a reply and the first
//! 8,000 bytes of a diff. A secret that lies across such a cut leaves no piece.

mod support;

use serde_json::json;
use support::files::write_journal;
use support::secrets::{
    PASSWORD_VARIABLE, assert_clean, assert_no_piece, finished, password, token,
};
use support::{Reply, Run, fake_ollama};

fn filler(length: usize) -> String {
    "one more line\n".repeat(length / 14 + 1)[..length].to_owned()
}

/// The reply and the diff of a run with these texts, as `show --json` prints them.
fn shown(reply: &str, diff: &str) -> [String; 2] {
    let model = fake_ollama(vec![Reply::Hang]);
    let run = Run::new("shown", &model.url);
    write_journal(
        &run,
        &finished(
            &json!({"response": reply}),
            diff,
            &json!({"outcome": "PASS"}),
        ),
    );
    let output = run
        .reader(&["show", "shown", "--json"])
        .env(PASSWORD_VARIABLE, password())
        .output()
        .expect("molly-core show");
    let _ = std::fs::remove_dir_all(&run.root);
    let view: serde_json::Value = serde_json::from_slice(&output.stdout).expect("json");
    [
        &view["stages"]["model"]["attempts"][0]["response"],
        &view["stages"]["patch_and_verdict"][0]["diff"],
    ]
    .map(|text| text.as_str().expect("text").to_owned())
}

#[test]
fn a_secret_across_the_cut_leaves_no_piece() {
    for secret in [token(), password()] {
        let text = |limit: usize| {
            let before = filler(limit - secret.len() / 2 - 1);
            format!("{before}\n{secret}\n{}", filler(3000))
        };
        for shown in shown(&text(2000), &text(8000)) {
            assert_no_piece(&shown, &secret);
            assert!(shown.starts_with("one more line\n"), "{shown}");
            assert!(shown.ends_with(" more bytes)"), "{shown}");
        }
    }
}

/// The limits and the note about the rest are those of the text without its secrets.
#[test]
fn the_first_2000_and_8000_bytes_are_shown() {
    let long = format!("{}\n{}", token(), filler(9000));
    let marker = "[redacted:github_token]\n";
    let expected = |limit: usize| {
        let kept = filler(9000)[..limit - marker.len()].to_owned();
        format!("{marker}{kept}\n… ({} more bytes)", 9024 - limit)
    };
    assert_eq!(shown(&long, &long), [expected(2000), expected(8000)]);
    assert_eq!(
        shown(&filler(2000), &filler(8000)),
        [filler(2000), filler(8000)]
    );
}

#[test]
fn a_character_at_the_cut_is_left_out_and_not_broken() {
    let text = format!("a{}", "é".repeat(5000));
    let expected = |whole: usize| {
        let rest = text.len() - 1 - 2 * whole;
        format!("a{}\n… ({rest} more bytes)", "é".repeat(whole))
    };
    let shown = shown(&text, &text);
    shown.iter().for_each(|text| assert_clean(text));
    assert_eq!(shown, [expected(999), expected(3999)]);
}
