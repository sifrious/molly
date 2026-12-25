//! `molly_lesson` against the PHP server: the bundled map, the catalogue, local Tuitor packs and
//! every input error.

mod common;

use common::{Fixture, assert_parity, call};
use serde_json::{Value, json};

fn fixture() -> Option<Fixture> {
    match Fixture::build() {
        Ok(fixture) => Some(fixture),
        Err(reason) => {
            eprintln!("SKIPPED parity_lesson: the PHP oracle is unavailable: {reason}");
            None
        }
    }
}

fn write(path: &std::path::Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn lessons_match_php_without_a_tuitor_folder() {
    let Some(fixture) = fixture() else { return };
    std::fs::remove_dir_all(&fixture.tuitor).unwrap();
    let requests = vec![
        call(1, "molly_lesson", json!({})),
        call(2, "molly_lesson", json!({"subject": "D"})),
        call(3, "molly_lesson", json!({"subject": "A"})),
        call(4, "molly_lesson", json!({"subject": "MME-6442"})),
        call(5, "molly_lesson", json!({"subject": "MME-0000"})),
        call(6, "molly_lesson", json!({"subject": "d"})),
    ];
    let lines = assert_parity(&fixture, "lesson without folder", &requests);
    assert!(lines[0].contains("TUITOR_PACKS_NOT_FOUND"));
}

#[test]
fn lessons_match_php_with_local_packs() {
    let Some(fixture) = fixture() else { return };
    // design-patterns-03@1 is installed with different files, so its digest is stale and 2 is newer.
    write(
        &fixture.tuitor.join("design-patterns-03/1/lesson.md"),
        "local copy\n",
    );
    write(
        &fixture.tuitor.join("design-patterns-03/1/sub/data.json"),
        "{}\n",
    );
    write(
        &fixture.tuitor.join("design-patterns-03/1/.DS_Store"),
        "ignored",
    );
    write(
        &fixture.tuitor.join("design-patterns-03/2/lesson.md"),
        "newer\n",
    );
    write(
        &fixture.tuitor.join("design-patterns-03/notes/ignored.txt"),
        "not a version\n",
    );
    // laravel-02 has no version folder 1.
    write(&fixture.tuitor.join("laravel-02/3/lesson.md"), "x\n");
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        "lesson.md",
        fixture.tuitor.join("design-patterns-03/1/link.md"),
    )
    .unwrap();
    let requests = vec![
        call(1, "molly_lesson", json!({})),
        call(2, "molly_lesson", json!({"subject": "D"})),
        call(3, "molly_lesson", json!({"subject": "MME-6442"})),
    ];
    let lines = assert_parity(&fixture, "lesson with packs", &requests);
    let first: Value = serde_json::from_str(&lines[1]).unwrap();
    let text = first["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("PACK_DIGEST_CHANGED"), "{text}");
}

#[test]
fn lesson_input_errors_match_php() {
    let Some(fixture) = fixture() else { return };
    let uuid = "0f0f0f0f-aaaa-4bbb-8ccc-0123456789ab";
    let requests = vec![
        call(1, "molly_lesson", json!({"subject": 5})),
        call(2, "molly_lesson", json!({"subject": "x".repeat(21)})),
        call(3, "molly_lesson", json!({"subject": "A", "finding": "k"})),
        call(4, "molly_lesson", json!({"finding": "k"})),
        call(5, "molly_lesson", json!({"revision": uuid})),
        call(
            6,
            "molly_lesson",
            json!({"revision": "nope", "finding": "k", "workspace": "/tmp"}),
        ),
        call(7, "molly_lesson", json!({"revision": uuid, "finding": "k"})),
        call(
            8,
            "molly_lesson",
            json!({"revision": uuid, "finding": "k", "workspace": "/tmp"}),
        ),
        call(9, "molly_lesson", json!({"extra": 1})),
        call(10, "molly_lesson", json!({"subject": ""})),
        call(11, "molly_lesson", json!({"workspace": "/tmp"})),
        call(
            12,
            "molly_lesson",
            json!({"finding": "x".repeat(101), "revision": uuid, "workspace": "/tmp"}),
        ),
    ];
    assert_parity(&fixture, "lesson inputs", &requests);
}
