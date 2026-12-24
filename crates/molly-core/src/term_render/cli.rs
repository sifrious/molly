//! `molly-core render`: draw one scene from a workspace event log, headless and deterministic.
//!
//! The command applies every event through the [`FrameScheduler`], which renders or drops an
//! intermediate frame for each one, applies `--keys` at the tick of the last event, and prints
//! the final frame. With `--replay-check` it does all of that twice from the same input and
//! exits 1 unless both runs print the same bytes and the same frame digests.

use std::io::Read;

use serde_json::{Value, json};

use super::assets::{AssetBundle, AssetStore};
use super::backend::{BackendRegistry, ExperimentalAdapterSpec};
use super::events::{SAMPLE_EVENTS, WorkspaceSnapshot, parse_events};
use super::navigator::{
    BackpressurePolicy, FrameDecision, FrameScheduler, KeyEvent, NavigationState,
};
use super::scene::{RenderClock, RenderMode, SceneContract, SceneId, Viewport, derive_frame};
use super::unicode::{sanitize_json, sanitize_str};

/// One frame window on the event clock. At most `--burst-budget` frames render per window.
pub const FRAME_INTERVAL_MS: u64 = 100;
const MAX_COLS: u16 = 1000;
const MAX_ROWS: u16 = 500;
const VALUE_FLAGS: [&str; 11] = [
    "--scene",
    "--events",
    "--mode",
    "--width",
    "--height",
    "--tick-ms",
    "--seed",
    "--keys",
    "--burst-budget",
    "--backend",
    "--adapter",
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct Options {
    scene: SceneId,
    events: Option<String>,
    mode: RenderMode,
    viewport: Viewport,
    tick_ms: Option<u64>,
    seed: u64,
    keys: Vec<KeyEvent>,
    burst_budget: u32,
    cache_off: bool,
    backend: String,
    adapters: Vec<ExperimentalAdapterSpec>,
    replay_check: bool,
}

fn number<T: std::str::FromStr>(flag: &str, value: &str) -> Result<T, String> {
    value
        .parse()
        .map_err(|_| format!("{flag} needs a whole number, not {value:?}."))
}

fn dimension(flag: &str, value: &str, max: u16) -> Result<u16, String> {
    let n: u16 = number(flag, value)?;
    if n > max {
        return Err(format!("{flag} is at most {max}."));
    }

    Ok(n)
}

impl Options {
    fn parse(args: &[&str]) -> Result<Options, String> {
        let mut pairs: Vec<(&str, &str)> = Vec::new();
        let mut switches: Vec<&str> = Vec::new();
        let mut rest = args.iter();
        while let Some(arg) = rest.next() {
            let (flag, inline) = match arg.split_once('=') {
                Some((flag, value)) if flag.starts_with("--") => (flag, Some(value)),
                _ => (*arg, None),
            };
            if VALUE_FLAGS.contains(&flag) {
                let value = match inline {
                    Some(value) => value,
                    None => rest
                        .next()
                        .copied()
                        .ok_or_else(|| format!("{flag} needs a value."))?,
                };
                if flag != "--adapter" && pairs.iter().any(|(f, _)| *f == flag) {
                    return Err(format!("{flag} is given twice."));
                }
                pairs.push((flag, value));
            } else if matches!(flag, "--cache-off" | "--replay-check") && inline.is_none() {
                if switches.contains(&flag) {
                    return Err(format!("{flag} is given twice."));
                }
                switches.push(flag);
            } else {
                return Err(format!("Unknown render option {flag}."));
            }
        }
        let value = |flag: &str| pairs.iter().find(|(f, _)| *f == flag).map(|(_, v)| *v);

        let scene = value("--scene")
            .ok_or("render needs --scene evidence-dag, code-trace or molly-status.")?;
        let scene = SceneId::parse(scene).ok_or_else(|| {
            format!("Unknown scene {scene}. Scenes: evidence-dag, code-trace, molly-status.")
        })?;
        let mode = match value("--mode") {
            None => RenderMode::Ansi,
            Some(name) => RenderMode::parse(name).ok_or_else(|| {
                format!("Unknown mode {name}. Modes: ansi, reduced-motion, colorless, plain, json.")
            })?,
        };
        let keys = match value("--keys") {
            None => Vec::new(),
            Some(list) => list
                .split(',')
                .map(|name| {
                    KeyEvent::parse(name).ok_or_else(|| {
                        format!(
                            "Unknown key {name:?}. Keys: up, down, left, right, tab, enter, pageup, pagedown, p, c, q."
                        )
                    })
                })
                .collect::<Result<_, _>>()?,
        };
        let adapters = pairs
            .iter()
            .filter(|(flag, _)| *flag == "--adapter")
            .map(|(_, spec)| ExperimentalAdapterSpec::parse(spec))
            .collect::<Result<_, _>>()?;

        Ok(Options {
            scene,
            events: value("--events").map(str::to_owned),
            mode,
            viewport: Viewport {
                cols: value("--width").map_or(Ok(80), |v| dimension("--width", v, MAX_COLS))?,
                rows: value("--height").map_or(Ok(24), |v| dimension("--height", v, MAX_ROWS))?,
            },
            tick_ms: value("--tick-ms")
                .map(|v| number("--tick-ms", v))
                .transpose()?,
            seed: value("--seed").map_or(Ok(0), |v| number("--seed", v))?,
            keys,
            burst_budget: value("--burst-budget").map_or(Ok(1), |v| number("--burst-budget", v))?,
            cache_off: switches.contains(&"--cache-off"),
            backend: value("--backend").unwrap_or("native").to_owned(),
            adapters,
            replay_check: switches.contains(&"--replay-check"),
        })
    }
}

/// Run `molly-core render`. `Err` is a usage error. A failure after parsing is written on
/// stderr and returns exit code 1 with no output.
pub fn run(args: &[&str]) -> Result<(String, u8), String> {
    // The messages below echo option names, option values, file paths and adapter output. The
    // caller's bytes can carry terminal control sequences, so each message is sanitized before it
    // reaches stderr, the usage text, or the caller.
    let options = Options::parse(args).map_err(|message| sanitize_str(&message))?;

    match render(&options) {
        Ok(output) => Ok((output, 0)),
        Err(message) => {
            eprintln!("{}", sanitize_str(&message));
            Ok((String::new(), 1))
        }
    }
}

fn read_events(source: Option<&str>) -> Result<String, String> {
    match source {
        None => Ok(SAMPLE_EVENTS.to_owned()),
        Some("-") => {
            let mut text = String::new();
            std::io::stdin()
                .read_to_string(&mut text)
                .map_err(|error| format!("Cannot read events from stdin: {error}"))?;
            Ok(text)
        }
        Some(path) => std::fs::read_to_string(path)
            .map_err(|error| format!("Cannot read events from {path}: {error}")),
    }
}

/// What one run of the session produced.
struct Session {
    /// The encoded frame, or the JSON report in `json` mode.
    output: String,
    report: Option<Value>,
    digest: String,
    frame_digests: Vec<String>,
}

fn render(options: &Options) -> Result<String, String> {
    let events = read_events(options.events.as_deref())?;
    let first = session(options, &events)?;
    if !options.replay_check {
        return Ok(first.output);
    }

    let second = session(options, &events)?;
    if first.output != second.output
        || first.digest != second.digest
        || first.frame_digests != second.frame_digests
    {
        return Err(format!(
            "Replay check failed: two runs from the same input differ. Frame digests {} and {}.",
            first.digest, second.digest
        ));
    }
    let bytes = first.output.len();
    match first.report {
        Some(mut report) => {
            report["replay_check"] = json!({"runs": 2, "identical": true, "bytes": bytes});
            serde_json::to_string_pretty(&report).map_err(|error| error.to_string())
        }
        None => {
            eprintln!(
                "Replay check passed: 2 runs, {bytes} identical bytes, frame digest {}.",
                first.digest
            );
            Ok(first.output)
        }
    }
}

fn session(options: &Options, events_text: &str) -> Result<Session, String> {
    let events = parse_events(events_text)?;
    let assets = AssetStore::new(AssetBundle::builtin(), options.cache_off);
    let mut registry = BackendRegistry::default();
    for spec in &options.adapters {
        registry
            .register(spec.clone())
            .map_err(|error| error.to_string())?;
    }
    let backend = registry
        .select(&options.backend)
        .map_err(|error| error.to_string())?;
    let contract = SceneContract {
        scene: options.scene,
        seed: options.seed,
    };

    let mut snapshot = WorkspaceSnapshot::default();
    let mut nav = NavigationState::default();
    let mut scheduler = FrameScheduler::new(BackpressurePolicy {
        frame_interval_ms: FRAME_INTERVAL_MS,
        burst_budget: options.burst_budget,
    });
    let mut frames = Vec::new();
    let mut frame_digests = Vec::new();
    for event in &events {
        if scheduler.offer(&mut snapshot, event) == FrameDecision::Render {
            let clock = RenderClock {
                tick_ms: event.at_ms,
                frame_index: scheduler.telemetry().frames_rendered - 1,
            };
            let frame = derive_frame(
                &contract,
                &snapshot,
                &nav,
                clock,
                options.viewport,
                options.mode,
                &assets,
            )
            .map_err(|error| error.to_string())?;
            frames.push(json!({
                "frame_index": frame.clock.frame_index,
                "tick_ms": frame.clock.tick_ms,
                "events_applied": snapshot.events_applied,
                "digest": frame.digest,
            }));
            frame_digests.push(frame.digest);
        }
    }

    let now = snapshot.last_event_ms.unwrap_or(0);
    for key in &options.keys {
        nav.apply(*key, &snapshot, now);
    }
    let clock = RenderClock {
        tick_ms: options.tick_ms.unwrap_or(now),
        frame_index: scheduler.present(),
    };
    let frame = derive_frame(
        &contract,
        &snapshot,
        &nav,
        clock,
        options.viewport,
        options.mode,
        &assets,
    )
    .map_err(|error| error.to_string())?;
    let theme = assets
        .get()
        .map_err(|error| error.to_string())?
        .theme
        .clone();
    let encoded = backend
        .encode(&frame.buffer, options.mode, &theme)
        .map_err(|error| error.to_string())?;
    frame_digests.push(frame.digest.clone());

    if options.mode != RenderMode::Json {
        return Ok(Session {
            output: encoded,
            report: None,
            digest: frame.digest,
            frame_digests,
        });
    }

    let telemetry = scheduler.telemetry();
    let policy = scheduler.policy();
    let lines: Vec<&str> = if encoded.is_empty() && frame.buffer.rows() == 0 {
        Vec::new()
    } else {
        encoded.split('\n').collect()
    };
    let report = sanitize_json(json!({
        "format": "molly-term-frame/1",
        "scene": frame.scene.name(),
        "mode": frame.mode.name(),
        "backend": {
            "name": backend.name(),
            "capabilities": backend.capabilities().to_json(),
            "available": registry.names(),
        },
        "viewport": {"cols": frame.viewport.cols, "rows": frame.viewport.rows},
        "clock": {"tick_ms": frame.clock.tick_ms, "frame_index": frame.clock.frame_index},
        "seed": frame.seed,
        "frame_digest": frame.digest,
        "assets": {
            "manifest": assets.bundle().manifest_digest(),
            "bytes": assets.bundle().total_bytes(),
        },
        "workspace": snapshot.summary_json(),
        "navigation": nav.to_json(&snapshot),
        "backpressure": {
            "frame_interval_ms": policy.frame_interval_ms,
            "burst_budget": policy.burst_budget,
            "events_processed": telemetry.events_processed,
            "frames_rendered": telemetry.frames_rendered,
            "frames_dropped": telemetry.frames_dropped,
            "frames": frames,
        },
        "lines": lines,
    }));
    let output = serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?;

    Ok(Session {
        output,
        report: Some(report),
        digest: frame.digest,
        frame_digests,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn term_render_options_have_defaults_and_refuse_bad_values() {
        let options = Options::parse(&["--scene", "code-trace"]).expect("parses");
        assert_eq!(options.mode, RenderMode::Ansi);
        assert_eq!(options.viewport, Viewport { cols: 80, rows: 24 });
        assert_eq!(options.backend, "native");
        assert_eq!(options.burst_budget, 1);
        assert!(!options.cache_off && !options.replay_check);

        let options = Options::parse(&[
            "--scene=molly-status",
            "--keys",
            "tab,down,p",
            "--adapter",
            "a=/bin/cat",
            "--adapter=b=/bin/cat",
            "--cache-off",
        ])
        .expect("parses");
        assert_eq!(
            options.keys,
            vec![KeyEvent::Tab, KeyEvent::Down, KeyEvent::Pause]
        );
        assert_eq!(options.adapters.len(), 2);
        assert!(options.cache_off);

        for bad in [
            &["--mode", "json"][..],
            &["--scene", "nope"],
            &["--scene", "code-trace", "--width", "1001"],
            &["--scene", "code-trace", "--seed", "-1"],
            &["--scene", "code-trace", "--keys", "tab,,down"],
            &["--scene", "code-trace", "--mode", "fancy"],
            &["--scene", "code-trace", "--scene", "code-trace"],
            &["--scene", "code-trace", "--cache-off", "--cache-off"],
            &["--scene", "code-trace", "--cache-off=yes"],
            &["--scene", "code-trace", "--frobnicate"],
            &["--scene", "code-trace", "--adapter", "nameonly"],
            &["--scene"],
        ] {
            assert!(Options::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn term_render_runtime_failures_exit_one_without_output() {
        let result = run(&[
            "--scene",
            "code-trace",
            "--events",
            "/nonexistent/molly-events.jsonl",
        ]);
        assert_eq!(result, Ok((String::new(), 1)));
        let result = run(&["--scene", "code-trace", "--backend", "ink"]);
        assert_eq!(result, Ok((String::new(), 1)));
    }
}
