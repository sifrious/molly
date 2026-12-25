//! `molly-route`: write `route.json` for one attempt.
//!
//! ```text
//! molly-route --handoff <handoff.json> --routing <routing.json> --out <route.json>
//!             [--baseline <baseline.json>] [--history <attempts.json>] [--routed-at <rfc3339>]
//! ```
//!
//! `--baseline` is R4's Tarpit baseline result (`{status, receipt_sha256, accidental}`); without
//! it the baseline counts as missing and the route is refused. `--history` is `{number, previous}`
//! from R6's attempt ledger; without it this is attempt 1. Exit 0 wrote a routed decision,
//! 3 wrote a refusal (Merry raises the ask), 2 is a usage error, 1 could not read an input.

use std::process::ExitCode;

use molly_route::{Attempts, Baseline, Request};

const USAGE: &str = "Usage: molly-route --handoff <handoff.json> --routing <routing.json> --out <route.json> \
[--baseline <baseline.json>] [--history <attempts.json>] [--routed-at <rfc3339>]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => ExitCode::from(code),
        Err((message, code)) => {
            eprintln!("{message}");
            ExitCode::from(code)
        }
    }
}

fn run(args: &[String]) -> Result<u8, (String, u8)> {
    let usage = |m: String| (format!("{m}\n{USAGE}"), 2);
    let read_err = |m: String| (m, 1);
    let mut flags = std::collections::BTreeMap::new();
    let mut iter = args.iter();
    while let Some(flag) = iter.next() {
        let name = flag
            .strip_prefix("--")
            .ok_or_else(|| usage(format!("unexpected argument {flag}")))?;
        if ![
            "handoff",
            "routing",
            "out",
            "baseline",
            "history",
            "routed-at",
        ]
        .contains(&name)
        {
            return Err(usage(format!("unknown flag {flag}")));
        }
        let value = iter
            .next()
            .ok_or_else(|| usage(format!("{flag} needs a value")))?;
        if flags.insert(name, value.clone()).is_some() {
            return Err(usage(format!("{flag} given twice")));
        }
    }
    let need = |name: &str| {
        flags
            .get(name)
            .cloned()
            .ok_or_else(|| usage(format!("--{name} is required")))
    };
    let read = |path: &str| std::fs::read(path).map_err(|e| read_err(format!("{path}: {e}")));

    let handoff_bytes = read(&need("handoff")?)?;
    let config_bytes = read(&need("routing")?)?;
    let out = need("out")?;
    let baseline = match flags.get("baseline") {
        Some(path) => {
            serde_json::from_slice(&read(path)?).map_err(|e| read_err(format!("{path}: {e}")))?
        }
        None => Baseline::missing(),
    };
    let attempts = match flags.get("history") {
        Some(path) => {
            serde_json::from_slice(&read(path)?).map_err(|e| read_err(format!("{path}: {e}")))?
        }
        None => Attempts::first(),
    };

    let document = molly_route::route(&Request {
        handoff_bytes: &handoff_bytes,
        config_bytes: &config_bytes,
        baseline,
        attempts,
        routed_at: flags.get("routed-at").cloned(),
        current_files: None,
    })
    .map_err(read_err)?;

    let mut text = serde_json::to_string_pretty(&document).map_err(|e| read_err(e.to_string()))?;
    text.push('\n');
    std::fs::write(&out, text).map_err(|e| read_err(format!("{out}: {e}")))?;
    let refused = document
        .pointer("/decision/status")
        .and_then(|s| s.as_str())
        == Some("refused");
    Ok(if refused { 3 } else { 0 })
}
