//! `molly-core render`, headless: golden frames for every scene and mode, viewport sizes,
//! Unicode clipping, keyboard navigation, run states that follow events and nothing else,
//! frame backpressure, digest-bound assets, cache-off parity and deterministic replay.
//!
//! Every test runs the built binary. A width check uses its own small width table, not the
//! renderer's, so a wrong width in the renderer cannot hide behind the same mistake here.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const SCENES: [&str; 3] = ["evidence-dag", "code-trace", "molly-status"];
const MODES: [&str; 5] = ["ansi", "reduced-motion", "colorless", "plain", "json"];
const SIZES: [(u16, u16); 4] = [(20, 6), (40, 12), (80, 24), (160, 40)];

fn molly_core() -> Command {
    Command::new(env!("CARGO_BIN_EXE_molly-core"))
}

fn render_with(args: &[&str], stdin: Option<&str>) -> Output {
    let mut command = molly_core();
    command.arg("render").args(args);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    command.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let mut child = command.spawn().expect("molly-core starts");
    if let Some(text) = stdin {
        let mut pipe = child.stdin.take().expect("stdin");
        pipe.write_all(text.as_bytes()).expect("events written");
    }

    child.wait_with_output().expect("molly-core runs")
}

/// Stdout of a render that must succeed.
fn render(args: &[&str]) -> String {
    let output = render_with(args, None);
    assert!(
        output.status.success(),
        "render {args:?} exited {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    String::from_utf8(output.stdout).expect("UTF-8 output")
}

fn render_events(args: &[&str], events: &str) -> String {
    let mut all = vec!["--events", "-"];
    all.extend_from_slice(args);
    let output = render_with(&all, Some(events));
    assert!(
        output.status.success(),
        "render {args:?} exited {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    String::from_utf8(output.stdout).expect("UTF-8 output")
}

fn json_frame(args: &[&str]) -> Value {
    let mut all = args.to_vec();
    all.extend_from_slice(&["--mode", "json"]);
    serde_json::from_str(&render(&all)).expect("json mode prints JSON")
}

fn json_events(args: &[&str], events: &str) -> Value {
    let mut all = args.to_vec();
    all.extend_from_slice(&["--mode", "json"]);
    serde_json::from_str(&render_events(&all, events)).expect("json mode prints JSON")
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Output lines without the final newline `molly-core` prints.
fn lines(output: &str) -> Vec<&str> {
    output
        .strip_suffix('\n')
        .unwrap_or(output)
        .split('\n')
        .collect()
}

/// Remove SGR sequences (`ESC [ digits/semicolons m`), the only escapes the renderer writes.
fn strip_sgr(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            let mut parameters = String::new();
            for next in chars.by_ref() {
                if next == 'm' {
                    break;
                }
                parameters.push(next);
            }
            assert!(
                parameters.bytes().all(|b| b.is_ascii_digit() || b == b';'),
                "only SGR sequences are written, got ESC[{parameters}"
            );
            continue;
        }
        out.push(ch);
    }

    out
}

/// An independent column count for the characters these tests use.
fn oracle_width(line: &str) -> usize {
    let wide = |c: u32| {
        matches!(c,
            0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF | 0xA000..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1F64F
            | 0x1F680..=0x1F6FF | 0x1F900..=0x1F9FF | 0x20000..=0x3FFFD
            | 0x23F3 | 0x2705 | 0x274C | 0x2728)
    };
    let mut width = 0;
    let mut after_zwj = false;
    let mut open_flag = false;
    for ch in line.chars() {
        let c = u32::from(ch);
        if after_zwj {
            after_zwj = false;
            continue;
        }
        if c == 0x200D {
            after_zwj = true;
            continue;
        }
        if matches!(c, 0x0300..=0x036F | 0x20D0..=0x20FF | 0xFE00..=0xFE0F | 0x1F3FB..=0x1F3FF | 0x3099..=0x309A)
        {
            continue;
        }
        if (0x1F1E6..=0x1F1FF).contains(&c) {
            if !open_flag {
                width += 2;
            }
            open_flag = !open_flag;
            continue;
        }
        open_flag = false;
        width += if wide(c) { 2 } else { 1 };
    }

    width
}

fn assert_fits(output: &str, cols: u16, rows: u16, context: &str) {
    let text = strip_sgr(output);
    let frame = lines(&text);
    if rows == 0 {
        assert!(
            text.trim_end_matches('\n').is_empty(),
            "{context}: a zero-row frame is empty"
        );
        return;
    }
    assert_eq!(
        frame.len(),
        usize::from(rows),
        "{context}: one line per row"
    );
    for line in frame {
        assert!(
            oracle_width(line) <= usize::from(cols),
            "{context}: {line:?} is {} columns, the frame is {cols}",
            oracle_width(line)
        );
    }
}

// BEGIN GOLDENS
// Regenerate after a deliberate change to a scene, a glyph or the sample events.
const EVIDENCE_DAG_PLAIN: &str = r#"* Evidence DAG  2 blocked  2 running  1 unreported  1 paused  1 queued  1 cance~
Nodes
  + t1 passed +2
  * t5 running x1 -1
  = t7 paused
  ? review unreported
    * t2 running .1 < t1
    # t6 blocked < t5
      # t3 blocked < t2
      - t8 cancelled < t6 t7 review
        o t4 queued < t3
Selected node: t1
Write failing checkout test
state + passed since 700ms
session checkout  worker w1
progress ######## 3/3 tests
checks + red + pest
process php artisan test --filter=Checkout (exit 0)
history queued, running, passed
Blocked dependencies
! t3 < t2: PriceCalculator not extracted yet
! t3 < lock:db-migrations: migration lock held by another session
! t6 < t5: strings not extracted
live  focus sessions  56 events  tab pane  arrows move  enter select  pgup/pgdn~
"#;

const CODE_TRACE_PLAIN: &str = r#"* Code trace  examples/VerifyTask.php  line 11/14
 1 | <?php
 2 |
 3 | namespace App\Actions;
 4 |
 5 | // 検証: RED first, then GREEN ✅
 6 | final class VerifyTask
 7 | {
 8 |     public function __invoke(Task $task): Verdict
 9 |     {
10 |         $red = $this->runner->red($task);
11 |         $green = $this->runner->green($task);_










typing-script.v1  visual replay only; task state comes from events
live  focus sessions  56 events  tab pane  arrows move  enter select  pgup/pgdn~
"#;

const MOLLY_STATUS_PLAIN: &str = r#"* Molly workspace  2 blocked  2 running  1 unreported  1 paused  1 queued  1 ca~
> Sessions
> checkout Checkout refactor  1 queued  1 running  1 blocked  1 passed
  i18n Translate 設定 labels  1 running  1 blocked  1 paused  1 cancelled
Parallel workers
  + w1 t1 passed     ######## 3/3 tests  Write failing checkout test
  * w2 t2 running    ###..... 18/40 tests  Extract PriceCalculator
  * w3 t5 running    #####... 9/14 strings  Extract 設定 strings
  = w4 t7 paused     no progress reported, 4 events  Check RTL layout
Blocked dependencies
! t3 < t2: PriceCalculator not extracted yet
! t3 < lock:db-migrations: migration lock held by another session
! t6 < t5: strings not extracted
Recovery
~ t5 resume_from_journal attempt 2 at 800ms  now running
Log
 1450ms w2 PASS  Tests\Unit\PriceCalculatorTest > applies coupons
 1450ms w2 PASS  Tests\Unit\PriceCalculatorTest > rounds half up
 1450ms w2 PASS  Tests\Unit\PriceCalculatorTest > adds tax
 1450ms w2 PASS  Tests\Unit\PriceCalculatorTest > keeps currency
 1450ms w2 FAIL  Tests\Unit\PriceCalculatorTest > splits shipping
 1450ms w2 PASS  Tests\Unit\PriceCalculatorTest > zero cart
 1500ms w3 resumed: 9/14 strings
live  focus sessions  56 events  tab pane  arrows move  enter select  pgup/pgdn~
"#;

const GOLDEN_SHA256: [(&str, &str, &str); 15] = [
    (
        "evidence-dag",
        "ansi",
        "0d88fd1b2eee9f6fe674dba21f0ce6bf2913fae4fb92d7713d078be908c12620",
    ),
    (
        "evidence-dag",
        "reduced-motion",
        "3b4468e6850a6f137d499b1f9bdb29b9ef381de47a9cf89e12c1cdad4d319e2c",
    ),
    (
        "evidence-dag",
        "colorless",
        "a17cb260d2fc2574db1548d31d5ec61af2b3f29464585443dbe22ad92f06be4b",
    ),
    (
        "evidence-dag",
        "plain",
        "6dc967e95ebeedc937cdfb56d806431a23dc43fc72355b27274ff654ac2c34b4",
    ),
    (
        "evidence-dag",
        "json",
        "c25ab3dc55cd21b810f27b51b2a5cfdd39857d9086f3c83ab2e842ee78ccf20a",
    ),
    (
        "code-trace",
        "ansi",
        "a7e9cdafd0eee9a49e4f0a95a02104ca6f02517e73639e779b5ecee3e6bb0496",
    ),
    (
        "code-trace",
        "reduced-motion",
        "95861760b9c87163eb5080c7d1119e3ac97c44c167c7ab232ed67626f8cad54f",
    ),
    (
        "code-trace",
        "colorless",
        "408f34a886f7e198890b8a065efc19163f871011fad64530792363f26f1d365f",
    ),
    (
        "code-trace",
        "plain",
        "b76b5e133a704bffc685cd712f33bfb42ef09612fcdf20cb162fa75be1bc701b",
    ),
    (
        "code-trace",
        "json",
        "b15a07d485650626685f2c115a8b2aa025f8af2c00ed44c67077ef44fe454e5f",
    ),
    (
        "molly-status",
        "ansi",
        "d1da82a949b0c725c93428ac82306aaec0e0dce573cf19d8c94b88dc3b0d245d",
    ),
    (
        "molly-status",
        "reduced-motion",
        "d6f191650a2a1a88a2ceb365ee257dd0828624db7428cbc15a2e7f1b503bb175",
    ),
    (
        "molly-status",
        "colorless",
        "d47c976c88a8fa777dd0c14ef0037f48a3db6c57ca5fc9688786425691efcc34",
    ),
    (
        "molly-status",
        "plain",
        "5735844c2935af1123b07543a69c529931d9490eebc56c77466526e54464a1ce",
    ),
    (
        "molly-status",
        "json",
        "af2a31b608a9188eeac0f2261cee60080ff4ad0fd3c09d717d96d9e1cb3536cf",
    ),
];

// END GOLDENS

#[test]
fn golden_plain_frames_for_every_scene() {
    for (scene, golden) in [
        ("evidence-dag", EVIDENCE_DAG_PLAIN),
        ("code-trace", CODE_TRACE_PLAIN),
        ("molly-status", MOLLY_STATUS_PLAIN),
    ] {
        let output = render(&["--scene", scene, "--mode", "plain"]);
        assert_eq!(output, golden, "{scene} plain frame changed:\n{output}");
    }
}

#[test]
fn golden_digests_for_every_scene_and_mode() {
    let mut seen = 0;
    for (scene, mode, digest) in GOLDEN_SHA256 {
        let output = render(&["--scene", scene, "--mode", mode]);
        assert_eq!(
            sha256(output.as_bytes()),
            digest,
            "{scene} {mode} output changed:\n{output}"
        );
        seen += 1;
    }
    assert_eq!(seen, SCENES.len() * MODES.len());
    for scene in SCENES {
        for mode in MODES {
            assert!(
                GOLDEN_SHA256
                    .iter()
                    .any(|(s, m, _)| *s == scene && *m == mode),
                "{scene} {mode} has a golden"
            );
        }
    }
}

#[test]
fn each_mode_writes_what_it_promises() {
    for scene in SCENES {
        let ansi = render(&["--scene", scene, "--mode", "ansi"]);
        assert!(ansi.contains("\u{1b}["), "{scene}: ansi has SGR color");
        let reduced = render(&["--scene", scene, "--mode", "reduced-motion"]);
        assert!(
            reduced.contains("\u{1b}["),
            "{scene}: reduced-motion keeps color"
        );

        let colorless = render(&["--scene", scene, "--mode", "colorless"]);
        assert!(
            !colorless.contains('\u{1b}'),
            "{scene}: colorless has no escape"
        );
        assert_eq!(
            strip_sgr(&reduced),
            colorless,
            "{scene}: reduced-motion is colorless plus color"
        );

        let plain = render(&["--scene", scene, "--mode", "plain"]);
        assert!(
            plain.chars().all(|c| c == '\n' || !c.is_control()),
            "{scene}: plain has no control character but LF"
        );
        assert!(!plain.contains('\r'), "{scene}: LF line endings");
        assert!(plain.ends_with('\n'), "{scene}: the last line ends with LF");

        let frame = json_frame(&["--scene", scene]);
        for key in [
            "scene",
            "mode",
            "backend",
            "viewport",
            "clock",
            "seed",
            "frame_digest",
            "workspace",
            "navigation",
            "backpressure",
            "lines",
        ] {
            assert!(frame.get(key).is_some(), "{scene}: json has {key}");
        }
        assert_eq!(frame["scene"], scene);
        assert_eq!(frame["mode"], "json");
        assert_eq!(frame["backend"]["name"], "native");
        assert_eq!(frame["viewport"], json!({"cols": 80, "rows": 24}));
        assert!(
            frame["frame_digest"]
                .as_str()
                .is_some_and(|d| d.len() == "sha256:".len() + 64 && d.starts_with("sha256:")),
            "{scene}: a SHA-256 frame digest"
        );
        let json_lines: Vec<&str> = frame["lines"]
            .as_array()
            .expect("lines")
            .iter()
            .map(|l| l.as_str().expect("a line"))
            .collect();
        assert_eq!(
            json_lines,
            lines(&plain),
            "{scene}: json lines are the plain frame"
        );
    }
}

#[test]
fn only_ansi_moves_between_ticks() {
    for scene in ["molly-status", "evidence-dag"] {
        let at =
            |mode: &str, tick: &str| render(&["--scene", scene, "--mode", mode, "--tick-ms", tick]);
        assert_ne!(
            at("ansi", "1500"),
            at("ansi", "1580"),
            "{scene}: the spinner turns in ansi"
        );
        for mode in ["reduced-motion", "colorless", "plain"] {
            assert_eq!(
                at(mode, "1500"),
                at(mode, "1580"),
                "{scene} {mode} is static"
            );
            assert_eq!(
                at(mode, "1500"),
                at(mode, "987654"),
                "{scene} {mode} is static"
            );
        }
        // JSON reports the clock it was asked for; the frame it describes does not move.
        let json_at = |tick: &str| json_frame(&["--scene", scene, "--tick-ms", tick]);
        let (early, late) = (json_at("1500"), json_at("987654"));
        assert_eq!(
            early["lines"], late["lines"],
            "{scene} json lines are static"
        );
        assert_eq!(
            early["frame_digest"], late["frame_digest"],
            "{scene} json digest is static"
        );
        assert_ne!(early["clock"], late["clock"]);
    }

    // The code trace types one character per char_ms in ansi; other modes move a whole line at a time.
    let trace = |mode: &str, tick: &str| {
        render(&["--scene", "code-trace", "--mode", mode, "--tick-ms", tick])
    };
    assert_ne!(trace("ansi", "1300"), trace("ansi", "1314"));
    assert_eq!(trace("plain", "1300"), trace("plain", "1314"));
    assert_ne!(
        trace("plain", "300"),
        trace("plain", "1300"),
        "a later line is a new state"
    );
}

#[test]
fn the_seed_shifts_motion_only() {
    let at = |mode: &str, seed: &str| {
        render(&["--scene", "molly-status", "--mode", mode, "--seed", seed])
    };
    assert_ne!(
        at("ansi", "0"),
        at("ansi", "7"),
        "the seed shifts spinner phases"
    );
    assert_eq!(at("ansi", "7"), at("ansi", "7"));
    assert_eq!(at("plain", "0"), at("plain", "7"));
    let a = json_frame(&["--scene", "molly-status", "--seed", "18446744073709551615"]);
    assert_eq!(a["seed"], json!(18_446_744_073_709_551_615u64));
}

#[test]
fn every_scene_fits_every_viewport() {
    for scene in SCENES {
        for (cols, rows) in SIZES {
            for mode in ["ansi", "colorless", "plain"] {
                let output = render(&[
                    "--scene",
                    scene,
                    "--mode",
                    mode,
                    "--width",
                    &cols.to_string(),
                    "--height",
                    &rows.to_string(),
                ]);
                assert_fits(
                    &output,
                    cols,
                    rows,
                    &format!("{scene} {mode} {cols}x{rows}"),
                );
            }
            let frame = json_frame(&[
                "--scene",
                scene,
                "--width",
                &cols.to_string(),
                "--height",
                &rows.to_string(),
            ]);
            assert_eq!(frame["viewport"], json!({"cols": cols, "rows": rows}));
            assert_eq!(
                frame["lines"].as_array().map(Vec::len),
                Some(usize::from(rows))
            );
        }
    }
}

#[test]
fn degenerate_viewports_render_without_panicking() {
    for scene in SCENES {
        for (cols, rows) in [(0, 0), (0, 5), (5, 0), (1, 1), (2, 2), (3, 1), (1, 3)] {
            for mode in MODES {
                let output = render(&[
                    "--scene",
                    scene,
                    "--mode",
                    mode,
                    "--width",
                    &cols.to_string(),
                    "--height",
                    &rows.to_string(),
                ]);
                if mode != "json" {
                    assert_fits(
                        &output,
                        cols,
                        rows,
                        &format!("{scene} {mode} {cols}x{rows}"),
                    );
                }
            }
        }
    }
}

#[test]
fn the_three_scenes_show_their_parts() {
    let dag = render(&[
        "--scene",
        "evidence-dag",
        "--mode",
        "colorless",
        "--width",
        "160",
        "--height",
        "40",
    ]);
    for part in [
        "Evidence DAG",
        "t2 running",
        "← t1",
        "← t6 t7 review",
        "review unreported",
        "✔2",
        "✘1",
        "⊘1",
        "Selected node: t1",
        "Blocked dependencies",
        "t3 ← lock:db-migrations: migration lock held by another session",
    ] {
        assert!(dag.contains(part), "evidence-dag shows {part:?}\n{dag}");
    }

    let trace = render(&["--scene", "code-trace", "--mode", "colorless"]);
    for part in [
        "Code trace",
        "examples/VerifyTask.php",
        "line 11/14",
        " 1 │ <?php",
        "10 │         $red",
        "typing-script.v1",
    ] {
        assert!(trace.contains(part), "code-trace shows {part:?}\n{trace}");
    }
    let ansi = render(&["--scene", "code-trace", "--mode", "ansi"]);
    assert!(
        ansi.contains("\u{1b}[0;30;43m$green"),
        "the active span is highlighted\n{ansi}"
    );

    let status = render(&["--scene", "molly-status", "--mode", "colorless"]);
    for part in [
        "Molly workspace",
        "checkout Checkout refactor",
        "i18n Translate 設定 labels",
        "Parallel workers",
        "w2 t2 running",
        "18/40 tests",
        "no progress reported, 4 events",
        "⊗ t3 ← t2: PriceCalculator not extracted yet",
        "↻ t5 resume_from_journal attempt 2 at 800ms  now running",
        "1500ms w3 resumed: 9/14 strings",
    ] {
        assert!(
            status.contains(part),
            "molly-status shows {part:?}\n{status}"
        );
    }
}

const UNICODE_EVENTS: &str = r#"{"at_ms":0,"type":"session_started","session":"多言語","title":"多言語 セッション 🌏"}
{"at_ms":1,"type":"worker_started","session":"多言語","worker":"w漢","label":"翻訳"}
{"at_ms":2,"type":"task_queued","session":"多言語","task":"翻訳1","title":"絵文字 👩‍💻 と 🇯🇵 フラグ","worker":"w漢"}
{"at_ms":3,"type":"task_queued","session":"多言語","task":"한국어","title":"한국어 테스트 👍🏽","depends_on":["翻訳1"]}
{"at_ms":4,"type":"state_changed","task":"翻訳1","state":"running"}
{"at_ms":5,"type":"log","session":"多言語","worker":"w漢","task":"翻訳1","line":"café ✅ 設定 \u001b[31mred\u001b[0m \u0007bell"}
{"at_ms":6,"type":"dependency_blocked","task":"한국어","blocker":"翻訳1","reason":"待機中 ⏳ for 🇫🇷 strings"}
{"at_ms":7,"type":"progress","task":"翻訳1","done":2,"total":7,"unit":"文字列"}
"#;

#[test]
fn unicode_clips_without_splitting_or_escaping() {
    for scene in SCENES {
        for cols in 15..=48 {
            for mode in ["ansi", "colorless", "plain"] {
                let output = render_events(
                    &[
                        "--scene",
                        scene,
                        "--mode",
                        mode,
                        "--width",
                        &cols.to_string(),
                        "--height",
                        "14",
                    ],
                    UNICODE_EVENTS,
                );
                assert_fits(&output, cols, 14, &format!("{scene} {mode} {cols} cols"));
                if mode != "ansi" {
                    assert!(
                        !output.contains('\u{1b}'),
                        "{scene} {mode}: event text cannot inject escapes"
                    );
                }
                assert!(!output.contains('\u{7}'), "{scene} {mode}: no bell");
            }
        }
    }

    let wide = render_events(
        &[
            "--scene",
            "molly-status",
            "--mode",
            "plain",
            "--width",
            "160",
            "--height",
            "30",
        ],
        UNICODE_EVENTS,
    );
    assert!(
        wide.contains("cafe\u{301} ✅ 設定 \u{FFFD}[31mred\u{FFFD}[0m \u{FFFD}bell"),
        "{wide}"
    );
    assert!(wide.contains("絵文字 👩\u{200D}💻 と 🇯🇵 フラグ"), "{wide}");
    assert!(wide.contains("2/7 文字列"), "{wide}");
    assert!(
        wide.contains("! 한국어 < 翻訳1: 待機中 ⏳ for 🇫🇷 strings"),
        "{wide}"
    );

    // A combining mark stays on its base when the line is cut right after it.
    for cols in 20..=40 {
        let output = render_events(
            &[
                "--scene",
                "molly-status",
                "--mode",
                "plain",
                "--width",
                &cols.to_string(),
                "--height",
                "30",
            ],
            UNICODE_EVENTS,
        );
        assert!(
            !output.contains("\n\u{301}"),
            "{cols}: no orphan mark at a line start"
        );
        for line in lines(&output) {
            assert!(!line.starts_with('\u{301}'));
            if let Some(index) = line.find('\u{301}') {
                assert_eq!(
                    &line[index - 1..index],
                    "e",
                    "{cols}: the mark follows its e"
                );
            }
        }
    }
}

#[test]
fn keys_move_focus_select_and_scroll() {
    let frame = json_frame(&["--scene", "evidence-dag", "--keys", "tab,down,enter"]);
    let nav = &frame["navigation"];
    assert_eq!(nav["focus"], "nodes");
    assert_eq!(nav["worker"], "w2");
    assert_eq!(nav["selected"], "t2", "w2 is running t2");
    assert_eq!(nav["keys"], json!(["tab", "down", "enter"]));
    let plain = render(&[
        "--scene",
        "evidence-dag",
        "--mode",
        "plain",
        "--keys",
        "tab,down,enter",
    ]);
    assert!(plain.contains("Selected node: t2"), "{plain}");

    let frame = json_frame(&[
        "--scene",
        "evidence-dag",
        "--keys",
        "tab,tab,down,down,down,down,down,down,left,enter",
    ]);
    assert_eq!(
        frame["navigation"]["node"], "t2",
        "left follows t3's edge to t2"
    );
    assert_eq!(frame["navigation"]["selected"], "t2");

    let frame = json_frame(&["--scene", "molly-status", "--keys", "tab,tab,tab,pageup"]);
    assert_eq!(frame["navigation"]["focus"], "log");
    assert_eq!(frame["navigation"]["log_scroll"], 10);
    let scrolled = render(&[
        "--scene",
        "molly-status",
        "--mode",
        "plain",
        "--keys",
        "tab,tab,tab,pageup",
    ]);
    let live = render(&["--scene", "molly-status", "--mode", "plain"]);
    assert!(live.contains("resumed: 9/14 strings"));
    assert!(
        !scrolled.contains("resumed: 9/14 strings"),
        "the newest line scrolled away\n{scrolled}"
    );
    assert!(scrolled.contains("Log (10 back)"), "{scrolled}");
    let back = render(&[
        "--scene",
        "molly-status",
        "--mode",
        "plain",
        "--keys",
        "tab,tab,tab,pageup,pagedown",
    ]);
    assert_eq!(
        back,
        render(&[
            "--scene",
            "molly-status",
            "--mode",
            "plain",
            "--keys",
            "tab,tab,tab"
        ])
    );

    let frame = json_frame(&[
        "--scene",
        "molly-status",
        "--keys",
        "up,up,down,down,down,down",
    ]);
    assert_eq!(
        frame["navigation"]["session"], "i18n",
        "down stops at the last session"
    );
}

#[test]
fn pause_freezes_the_visual_clock_and_cancel_changes_no_task() {
    let at = |keys: &str, tick: &str| {
        render(&[
            "--scene",
            "molly-status",
            "--mode",
            "ansi",
            "--keys",
            keys,
            "--tick-ms",
            tick,
        ])
    };
    assert_ne!(at("tab", "1600"), at("tab", "9000"), "live frames move");
    assert_eq!(at("p", "1600"), at("p", "9000"), "paused frames do not");
    assert_ne!(at("p,p", "1600"), at("p,p", "9000"), "a second p resumes");
    let paused = json_frame(&[
        "--scene",
        "molly-status",
        "--keys",
        "p",
        "--tick-ms",
        "9000",
    ]);
    assert_eq!(paused["navigation"]["control"], "paused");
    assert_eq!(paused["navigation"]["paused_at_ms"], 1500);
    assert_eq!(paused["clock"]["tick_ms"], 1500);
    assert!(
        render(&["--scene", "molly-status", "--mode", "plain", "--keys", "p"])
            .contains("paused at 1500ms")
    );

    let before = json_frame(&["--scene", "molly-status"]);
    let cancelled = json_frame(&["--scene", "molly-status", "--keys", "c"]);
    assert_eq!(cancelled["navigation"]["control"], "cancel-requested");
    assert_eq!(
        cancelled["workspace"], before["workspace"],
        "cancel invents no state"
    );
    let plain = render(&["--scene", "molly-status", "--mode", "plain", "--keys", "c"]);
    assert!(
        plain.contains("cancel requested at 1500ms, no cancelled event yet"),
        "{plain}"
    );

    let quit = json_frame(&["--scene", "molly-status", "--keys", "q,tab,p"]);
    assert_eq!(quit["navigation"]["control"], "quit");
    assert_eq!(
        quit["navigation"]["keys"],
        json!(["quit"]),
        "keys after quit are ignored"
    );
    assert_eq!(quit["navigation"]["focus"], "sessions");
}

fn event(at_ms: u64, kind: Value) -> String {
    let mut value = json!({"at_ms": at_ms});
    if let (Some(target), Some(fields)) = (value.as_object_mut(), kind.as_object()) {
        target.extend(fields.clone());
    }
    format!("{value}\n")
}

fn task_json<'a>(frame: &'a Value, id: &str) -> &'a Value {
    frame["workspace"]["tasks"]
        .as_array()
        .and_then(|tasks| tasks.iter().find(|t| t["id"] == id))
        .unwrap_or_else(|| panic!("task {id} in {frame}"))
}

#[test]
fn run_state_follows_events_and_never_invents_progress() {
    let mut log = String::new();
    log += &event(
        0,
        json!({"type": "session_started", "session": "s", "title": "S"}),
    );
    log += &event(
        0,
        json!({"type": "task_queued", "session": "s", "task": "a", "title": "A", "depends_on": ["dep"]}),
    );
    let frame = json_events(&["--scene", "evidence-dag"], &log);
    assert_eq!(task_json(&frame, "a")["state"], "queued");
    assert_eq!(
        task_json(&frame, "dep")["state"],
        Value::Null,
        "named, never reported"
    );
    assert_eq!(frame["workspace"]["counts"]["unreported"], 1);
    assert!(
        render_events(&["--scene", "evidence-dag", "--mode", "plain"], &log)
            .contains("? dep unreported")
    );

    let steps = [
        (
            10,
            json!({"type": "state_changed", "task": "a", "state": "running"}),
            "running",
        ),
        (
            20,
            json!({"type": "state_changed", "task": "a", "state": "blocked", "reason": "lock"}),
            "blocked",
        ),
        (
            30,
            json!({"type": "state_changed", "task": "a", "state": "recovering"}),
            "recovering",
        ),
        (
            35,
            json!({"type": "log", "session": "s", "task": "a", "line": "still going"}),
            "recovering",
        ),
        (
            40,
            json!({"type": "state_changed", "task": "a", "state": "passed"}),
            "passed",
        ),
    ];
    for (at, kind, expected) in steps {
        log += &event(at, kind);
        for tick in ["0", "40", "1000000"] {
            let frame = json_events(&["--scene", "molly-status", "--tick-ms", tick], &log);
            let task = task_json(&frame, "a");
            assert_eq!(
                task["state"], expected,
                "after the event at {at}, at tick {tick}"
            );
            assert_eq!(task["progress"]["reported"], false, "no progress event yet");
            assert_eq!(frame["workspace"]["events_applied"], log.lines().count());
        }
        let plain = render_events(&["--scene", "molly-status", "--mode", "plain"], &log);
        assert!(!plain.contains('%'), "no percentage is ever drawn\n{plain}");
    }
    let frame = json_events(&["--scene", "molly-status"], &log);
    let history: Vec<&str> = task_json(&frame, "a")["transitions"]
        .as_array()
        .expect("transitions")
        .iter()
        .map(|t| t["to"].as_str().expect("state"))
        .collect();
    assert_eq!(
        history,
        ["queued", "running", "blocked", "recovering", "passed"]
    );
    assert_eq!(task_json(&frame, "a")["progress"]["events"], 6);

    // Reported progress stays what was reported, even after the task passes.
    let mut failing = String::new();
    failing += &event(
        0,
        json!({"type": "session_started", "session": "s", "title": "S"}),
    );
    failing += &event(
        0,
        json!({"type": "task_queued", "session": "s", "task": "b", "title": "B"}),
    );
    failing += &event(
        5,
        json!({"type": "state_changed", "task": "b", "state": "running"}),
    );
    failing += &event(
        6,
        json!({"type": "progress", "task": "b", "done": 3, "total": 10, "unit": "tests"}),
    );
    failing += &event(
        7,
        json!({"type": "state_changed", "task": "b", "state": "failed"}),
    );
    let frame = json_events(&["--scene", "molly-status"], &failing);
    let task = task_json(&frame, "b");
    assert_eq!(task["state"], "failed");
    assert_eq!(
        task["progress"],
        json!({"reported": true, "done": 3, "total": 10, "unit": "tests"})
    );
    let plain = render_events(&["--scene", "evidence-dag", "--mode", "plain"], &failing);
    assert!(plain.contains("progress ##...... 3/10 tests"), "{plain}");

    // An empty log draws an honest empty frame.
    let empty = json_events(&["--scene", "molly-status"], "");
    assert_eq!(empty["workspace"]["events_applied"], 0);
    assert!(
        render_events(&["--scene", "evidence-dag", "--mode", "plain"], "")
            .contains("no tasks reported")
    );
}

#[test]
fn bursts_drop_intermediate_frames_but_keep_every_event() {
    let mut log = event(
        0,
        json!({"type": "session_started", "session": "s", "title": "S"}),
    );
    for i in 0..200 {
        log += &event(
            1_000,
            json!({"type": "log", "session": "s", "line": format!("burst {i}")}),
        );
    }
    log += &event(
        1_250,
        json!({"type": "log", "session": "s", "line": "after the burst"}),
    );

    let frame = json_events(&["--scene", "molly-status", "--burst-budget", "1"], &log);
    let pressure = &frame["backpressure"];
    assert_eq!(pressure["events_processed"], 202);
    assert_eq!(frame["workspace"]["events_applied"], 202);
    assert_eq!(
        frame["workspace"]["log_lines"], 201,
        "every log event is kept"
    );
    assert_eq!(pressure["frames_dropped"], 199);
    assert_eq!(
        pressure["frames_rendered"], 4,
        "one per window, and the final frame"
    );
    let frames = pressure["frames"].as_array().expect("frames");
    assert_eq!(frames.len(), 3);
    assert_eq!(
        frames[1]["events_applied"], 2,
        "the burst's first event renders, the rest drop"
    );
    let plain = render_events(
        &[
            "--scene",
            "molly-status",
            "--mode",
            "plain",
            "--height",
            "40",
        ],
        &log,
    );
    assert!(
        plain.contains("burst 199") && plain.contains("after the burst"),
        "{plain}"
    );

    let roomy = json_events(&["--scene", "molly-status", "--burst-budget", "1000"], &log);
    assert_eq!(roomy["backpressure"]["frames_dropped"], 0);
    assert_eq!(roomy["backpressure"]["frames_rendered"], 203);
    assert_eq!(
        roomy["lines"], frame["lines"],
        "dropping frames changes no final cell"
    );
    assert_eq!(roomy["frame_digest"], frame["frame_digest"]);

    let none = json_events(&["--scene", "molly-status", "--burst-budget", "0"], &log);
    assert_eq!(
        none["backpressure"]["frames_rendered"], 1,
        "only the final frame"
    );
    assert_eq!(none["frame_digest"], frame["frame_digest"]);
}

fn asset_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/term_render/assets")
}

#[test]
fn assets_are_bound_to_the_digests_in_their_manifest() {
    let manifest_bytes = std::fs::read(asset_dir().join("manifest.json")).expect("manifest");
    let manifest: Value = serde_json::from_slice(&manifest_bytes).expect("manifest JSON");
    let mut total = 0;
    for entry in manifest["assets"].as_array().expect("assets") {
        let name = entry["name"].as_str().expect("name");
        let bytes = std::fs::read(asset_dir().join(name)).expect("asset file");
        assert_eq!(
            entry["sha256"],
            sha256(&bytes),
            "{name} matches its manifest digest"
        );
        assert_eq!(entry["bytes"], bytes.len(), "{name} size");
        total += bytes.len();
    }
    assert!(total < 5 * 1024 * 1024, "assets stay under the 5 MB budget");

    let frame = json_frame(&["--scene", "code-trace"]);
    assert_eq!(
        frame["assets"]["manifest"],
        format!("sha256:{}", sha256(&manifest_bytes))
    );
    assert_eq!(frame["assets"]["bytes"], total);
}

#[test]
fn cache_off_renders_the_same_bytes() {
    for scene in SCENES {
        for mode in MODES {
            for keys in ["tab", "tab,tab,down,enter,p"] {
                let cached = render(&["--scene", scene, "--mode", mode, "--keys", keys]);
                let uncached = render(&[
                    "--scene",
                    scene,
                    "--mode",
                    mode,
                    "--keys",
                    keys,
                    "--cache-off",
                ]);
                assert_eq!(cached, uncached, "{scene} {mode} {keys}");
            }
        }
    }
}

#[test]
fn replay_gives_the_same_bytes_and_digests() {
    for scene in SCENES {
        for mode in MODES {
            let args = [
                "--scene",
                scene,
                "--mode",
                mode,
                "--keys",
                "tab,down",
                "--seed",
                "42",
                "--tick-ms",
                "1234",
            ];
            assert_eq!(render(&args), render(&args), "{scene} {mode}");
        }
        let first = json_frame(&["--scene", scene, "--seed", "9"]);
        let second = json_frame(&["--scene", scene, "--seed", "9"]);
        assert_eq!(first["frame_digest"], second["frame_digest"]);
        assert_eq!(
            first["backpressure"]["frames"],
            second["backpressure"]["frames"]
        );
    }

    let output = render_with(
        &[
            "--scene",
            "molly-status",
            "--mode",
            "ansi",
            "--replay-check",
        ],
        None,
    );
    assert!(output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("Replay check passed: 2 runs, "),
        "{stderr}"
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        render(&["--scene", "molly-status", "--mode", "ansi"]),
        "the replay check prints the same frame"
    );

    let checked = json_frame(&["--scene", "evidence-dag", "--replay-check"]);
    assert_eq!(checked["replay_check"]["runs"], 2);
    assert_eq!(checked["replay_check"]["identical"], true);
    let events = event(
        0,
        json!({"type": "session_started", "session": "s", "title": "S"}),
    );
    let output = render_with(
        &["--events", "-", "--scene", "molly-status", "--replay-check"],
        Some(&events),
    );
    assert!(
        output.status.success(),
        "events from stdin replay from the text read once"
    );
}

#[test]
fn the_native_backend_is_the_default_and_adapters_are_explicit() {
    let frame = json_frame(&["--scene", "molly-status"]);
    assert_eq!(frame["backend"]["name"], "native");
    assert_eq!(frame["backend"]["capabilities"]["external_process"], false);
    assert_eq!(frame["backend"]["available"], json!(["native"]));
    let explicit = render(&["--scene", "molly-status", "--backend", "native"]);
    assert_eq!(explicit, render(&["--scene", "molly-status"]));

    let output = render_with(&["--scene", "molly-status", "--backend", "ink"], None);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).trim(),
        "Unknown backend ink. Available: native."
    );
    assert!(output.stdout.is_empty());
}

#[cfg(unix)]
#[test]
fn a_registered_adapter_receives_the_frame_protocol() {
    let echoed = render(&[
        "--scene",
        "molly-status",
        "--mode",
        "plain",
        "--adapter",
        "echo=cat",
        "--backend",
        "echo",
    ]);
    let payload: Value = serde_json::from_str(&echoed).expect("cat echoes the payload");
    assert_eq!(payload["protocol"], "molly-term-frame/1");
    assert_eq!(payload["mode"], "plain");
    assert_eq!(payload["viewport"], json!({"cols": 80, "rows": 24}));
    assert_eq!(payload["theme"]["failed"], "31");
    assert_eq!(payload["runs"].as_array().map(Vec::len), Some(24));

    let native = json_frame(&["--scene", "molly-status", "--adapter", "echo=cat"]);
    let adapted = json_frame(&[
        "--scene",
        "molly-status",
        "--adapter",
        "echo=cat",
        "--backend",
        "echo",
    ]);
    assert_eq!(
        native["backend"]["name"], "native",
        "registering does not change the default"
    );
    assert_eq!(native["backend"]["available"], json!(["native", "echo"]));
    assert_eq!(adapted["backend"]["name"], "echo");
    assert_eq!(adapted["backend"]["capabilities"]["external_process"], true);
    assert_eq!(
        adapted["frame_digest"], native["frame_digest"],
        "the digest is over the native cells"
    );

    let failing = render_with(
        &[
            "--scene",
            "molly-status",
            "--adapter",
            "bad=false",
            "--backend",
            "bad",
        ],
        None,
    );
    assert_eq!(failing.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&failing.stderr).starts_with("Adapter bad failed:"));
}

#[test]
fn usage_errors_exit_two_and_runtime_errors_exit_one() {
    for args in [
        &["--mode", "plain"][..],
        &["--scene", "unknown"],
        &["--scene", "code-trace", "--mode", "sparkly"],
        &["--scene", "code-trace", "--keys", "escape"],
        &["--scene", "code-trace", "--width", "wide"],
        &["--scene", "code-trace", "--adapter", "no-program"],
    ] {
        let output = render_with(args, None);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("Usage:"),
            "{args:?}"
        );
    }

    let output = render_with(
        &[
            "--scene",
            "code-trace",
            "--adapter",
            "native=cat",
            "--backend",
            "native",
        ],
        None,
    );
    assert_eq!(output.status.code(), Some(1), "native is reserved");

    let output = render_with(
        &["--scene", "code-trace", "--events", "-"],
        Some("{\"at_ms\": \"soon\"}\n"),
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("events line 1:"));

    let output = render_with(
        &[
            "--scene",
            "code-trace",
            "--events",
            "/nonexistent/events.jsonl",
        ],
        None,
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .starts_with("Cannot read events from /nonexistent/events.jsonl")
    );
}

#[test]
fn json_mode_sanitizes_every_string_from_events() {
    // ESC, BEL, CR, BS, a tab, bidi overrides and isolates, and U+009B (8-bit CSI), which
    // JSON does not escape.
    let hostile =
        |label: &str| format!("{label}\u{1b}[31m\u{7}\r\u{8}\t\u{202E}\u{2066}\u{9b}31m!");
    let expected =
        |label: &str| format!("{label}\u{FFFD}[31m\u{FFFD}\u{FFFD}\u{FFFD} \u{FFFD}31m!");

    let mut log = String::new();
    log += &event(
        0,
        json!({"type": "session_started", "session": hostile("s"), "title": hostile("title")}),
    );
    log += &event(
        0,
        json!({"type": "worker_started", "session": hostile("s"), "worker": hostile("w"), "label": hostile("label")}),
    );
    log += &event(
        1,
        json!({"type": "task_queued", "session": hostile("s"), "task": hostile("t"), "title": hostile("ttl"), "worker": hostile("w"), "depends_on": [hostile("dep")]}),
    );
    log += &event(
        2,
        json!({"type": "dependency_blocked", "task": hostile("t"), "blocker": hostile("b"), "reason": hostile("why")}),
    );
    log += &event(
        3,
        json!({"type": "verification", "task": hostile("t"), "check": hostile("check"), "outcome": "passed", "detail": hostile("detail")}),
    );
    log += &event(
        4,
        json!({"type": "recovery", "task": hostile("t"), "action": hostile("act"), "attempt": 1}),
    );
    log += &event(
        5,
        json!({"type": "log", "session": hostile("s"), "task": hostile("t"), "line": hostile("line")}),
    );

    // Each scene and a key sequence that focuses a session, a worker and a node, so the
    // navigation block names the hostile ids too.
    for scene in ["molly-status", "evidence-dag", "code-trace"] {
        let output = render_with(
            &[
                "--events",
                "-",
                "--scene",
                scene,
                "--mode",
                "json",
                "--keys",
                "enter,enter",
                "--replay-check",
            ],
            Some(&log),
        );
        assert!(
            output.status.success(),
            "{scene}: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        // (a) The raw bytes.
        let bytes = &output.stdout;
        assert!(
            bytes
                .iter()
                .all(|b| *b == b'\n' || (*b >= 0x20 && *b != 0x7f)),
            "{scene}: a raw C0 control byte reached stdout"
        );
        assert!(
            !bytes.windows(2).any(|pair| pair == [0xC2, 0x9B]),
            "{scene}: a raw U+009B reached stdout"
        );

        // (b) The decoded strings and keys.
        let report: Value = serde_json::from_slice(bytes).expect("json mode prints JSON");
        fn walk(value: &Value, seen: &mut Vec<String>) {
            match value {
                Value::String(text) => seen.push(text.clone()),
                Value::Array(items) => items.iter().for_each(|item| walk(item, seen)),
                Value::Object(map) => {
                    for (key, item) in map {
                        seen.push(key.clone());
                        walk(item, seen);
                    }
                }
                _ => {}
            }
        }
        let mut strings = Vec::new();
        walk(&report, &mut strings);
        for text in &strings {
            assert!(
                !text.chars().any(|c| c.is_control()
                    || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')),
                "{scene}: unsafe character in {text:?}"
            );
        }

        let workspace = &report["workspace"];
        assert_eq!(workspace["sessions"][0]["id"], expected("s"));
        assert_eq!(workspace["sessions"][0]["title"], expected("title"));
        assert_eq!(workspace["workers"][0]["id"], expected("w"));
        assert_eq!(workspace["workers"][0]["session"], expected("s"));
        let task = task_json(&report, &expected("t"));
        assert_eq!(task["title"], expected("ttl"));
        assert_eq!(task["depends_on"][0], expected("dep"));
        assert_eq!(task["blockers"][0]["id"], expected("b"));
        assert_eq!(task["blockers"][0]["reason"], expected("why"));
        assert_eq!(task["checks"][0]["name"], expected("check"));
        assert_eq!(task["recovery"][0]["action"], expected("act"));
        assert_eq!(report["navigation"]["session"], expected("s"));
        assert_eq!(report["replay_check"]["identical"], true);
    }
}

/// The characters a terminal would act on: C0 ESC, DEL, the C1 controls and the bidi overrides.
fn terminal_control(ch: char) -> bool {
    ch == '\u{1b}'
        || ch == '\u{7f}'
        || ('\u{80}'..='\u{9f}').contains(&ch)
        || ('\u{202a}'..='\u{202e}').contains(&ch)
}

#[test]
fn render_errors_never_echo_terminal_control_bytes_from_the_command_line() {
    // ESC[31m, DEL, U+0085 (NEL), U+009B (CSI) and a right-to-left override, as the caller typed them.
    let hostile = "\u{1b}[31m\u{7f}\u{85}\u{9b}\u{202e}";
    let cases: [(&[&str], &str); 6] = [
        (&["--scene", "code-trace", "--backend"], "Unknown backend"),
        (
            &["--scene", "code-trace", "--events"],
            "Cannot read events from",
        ),
        (&["--scene", "code-trace", "--mode"], "Unknown mode"),
        (&["--scene", "code-trace", "--keys"], "Unknown key"),
        (
            &["--scene", "code-trace", "--width"],
            "needs a whole number",
        ),
        (&["--scene", "code-trace"], "Unknown render option"),
    ];
    for (flags, expected) in cases {
        let mut args: Vec<&str> = flags.to_vec();
        args.push(hostile);
        let output = render_with(&args, None);
        let stderr = String::from_utf8(output.stderr.clone()).expect("UTF-8 stderr");
        assert!(!output.status.success(), "{args:?} should fail");
        assert!(stderr.contains(expected), "{args:?}: {stderr}");
        assert!(
            !stderr.chars().any(terminal_control),
            "{args:?} wrote a control byte on stderr: {stderr:?}"
        );
        assert!(
            !output
                .stderr
                .windows(hostile.len())
                .any(|window| window == hostile.as_bytes()),
            "{args:?} echoed the hostile bytes raw"
        );
    }
}
