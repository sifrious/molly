//! `molly-core`: Molly's ported capabilities behind one command.
//!
//! The Laravel package calls `molly-core call` over the `molly-core/1` contract when
//! `MOLLY_RUST_CORE` names this binary, and runs its own PHP code when it does not or
//! when a call fails. Output for each capability matches the PHP implementation.

mod contract;

use std::io::{self, Read};
use std::process::ExitCode;

const USAGE: &str = "Usage:
  molly-core call                                  Read one molly-core/1 request on stdin, print one result.
  molly-core capabilities --json                   List the capabilities this binary serves.
  molly-core clever line-count --profile <profile> <path|->
  molly-core verify --repo <dir> --base <sha> --candidate-base <sha> --task <task.json> --diff <file> --out <dir>
  molly-core run --task <task.json> --workflow <workflow.yaml> --evidence <dir> [--ollama <url>]
                 [--run-id <id>] [--state <dir>] [--lease-ttl-ms <ms>]
                                                   Same --run-id resumes a killed run or replays a finished one.
  molly-core --version";

enum Failure {
    Usage(String),
    Read(String),
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    match run(&args) {
        Ok((output, code)) => {
            println!("{output}");
            ExitCode::from(code)
        }
        Err(Failure::Usage(message)) => {
            eprintln!("{message}\n\n{USAGE}");
            ExitCode::from(2)
        }
        Err(Failure::Read(message)) => {
            eprintln!("{message}");
            ExitCode::from(1)
        }
    }
}

fn run(args: &[&str]) -> Result<(String, u8), Failure> {
    match args {
        ["--version"] => Ok((format!("molly-core {}", env!("CARGO_PKG_VERSION")), 0)),
        ["capabilities", "--json"] => Ok((contract::capabilities().to_string(), 0)),
        ["call"] => {
            let request = read_stdin()?;
            let (status, result) = contract::call(&request);

            Ok((result.to_string(), status.exit_code()))
        }
        ["clever", "line-count", rest @ ..] => line_count(rest).map(|output| (output, 0)),
        ["verify", rest @ ..] => verify(rest),
        ["run", rest @ ..] => run_task(rest),
        _ => Err(Failure::Usage("Unknown command.".to_owned())),
    }
}

fn read_stdin() -> Result<Vec<u8>, Failure> {
    let mut buffer = Vec::new();
    io::stdin()
        .read_to_end(&mut buffer)
        .map_err(|error| Failure::Read(format!("Cannot read stdin: {error}")))?;

    Ok(buffer)
}

/// Print the blank, comment and code counts for one file, or stdin with `-`.
fn line_count(args: &[&str]) -> Result<String, Failure> {
    let ["--profile", profile, path] = args else {
        return Err(Failure::Usage(
            "line-count needs --profile <profile> and one path.".to_owned(),
        ));
    };

    let contents = if *path == "-" {
        read_stdin()?
    } else {
        std::fs::read(path)
            .map_err(|error| Failure::Read(format!("Cannot read {path}: {error}")))?
    };

    Ok(molly_complexity::count_lines(&contents, profile).to_json())
}

/// Read `--name value` pairs. Every flag must be one of `allowed`, and none may repeat.
fn flags<'a>(args: &[&'a str], allowed: &[&str]) -> Result<Vec<(&'a str, &'a str)>, Failure> {
    let mut pairs = Vec::new();

    for pair in args.chunks(2) {
        let [name, value] = pair else {
            return Err(Failure::Usage(format!("{} needs a value.", pair[0])));
        };

        if !allowed.contains(name) || pairs.iter().any(|(known, _)| known == name) {
            return Err(Failure::Usage(format!("Unexpected flag {name}.")));
        }

        pairs.push((*name, *value));
    }

    Ok(pairs)
}

fn required<'a>(pairs: &[(&str, &'a str)], name: &str) -> Result<&'a str, Failure> {
    pairs
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, value)| *value)
        .ok_or_else(|| Failure::Usage(format!("Missing {name}.")))
}

/// `molly-core verify`: the independent verifier, in its own process. Exit 0 for PASS,
/// 1 for FAIL and 3 for NOT_RUN or REVIEW_REQUIRED.
fn verify(args: &[&str]) -> Result<(String, u8), Failure> {
    let pairs = flags(
        args,
        &[
            "--repo",
            "--base",
            "--candidate-base",
            "--task",
            "--diff",
            "--out",
        ],
    )?;
    let task_path = required(&pairs, "--task")?;
    let task: molly_verify::Task = serde_json::from_slice(
        &std::fs::read(task_path)
            .map_err(|error| Failure::Read(format!("{task_path}: {error}")))?,
    )
    .map_err(|error| Failure::Read(format!("{task_path}: {error}")))?;
    let diff_path = required(&pairs, "--diff")?;
    let diff =
        std::fs::read(diff_path).map_err(|error| Failure::Read(format!("{diff_path}: {error}")))?;
    let out = std::path::PathBuf::from(required(&pairs, "--out")?);
    let scratch = molly_verify::scratch_dir("verify");

    std::fs::create_dir_all(&scratch).map_err(|error| Failure::Read(error.to_string()))?;

    let request = molly_verify::Request {
        repo: std::path::Path::new(required(&pairs, "--repo")?),
        frozen_base: required(&pairs, "--base")?,
        candidate_base: required(&pairs, "--candidate-base")?,
        diff: &diff,
        task: &task,
        scratch: &scratch,
    };
    let verdict = molly_verify::verify(&request);
    let document = verdict.to_json(&request);
    let _ = std::fs::remove_dir_all(&scratch);

    std::fs::create_dir_all(&out).map_err(|error| Failure::Read(error.to_string()))?;
    std::fs::write(
        out.join("verdict.json"),
        serde_json::to_vec_pretty(&document).unwrap_or_default(),
    )
    .map_err(|error| Failure::Read(error.to_string()))?;

    let code = match verdict.outcome {
        molly_verify::Outcome::Pass => 0,
        molly_verify::Outcome::Fail => 1,
        _ => 3,
    };

    Ok((document.to_string(), code))
}

/// `molly-core run`: one task end to end. Exit 0 only when the verifier said PASS, 1 for
/// FAIL, 3 for NOT_RUN or REVIEW_REQUIRED, and 4 when another process holds the run's
/// lease or this one lost it.
fn run_task(args: &[&str]) -> Result<(String, u8), Failure> {
    let pairs = flags(
        args,
        &[
            "--task",
            "--workflow",
            "--evidence",
            "--ollama",
            "--run-id",
            "--state",
            "--lease-ttl-ms",
        ],
    )?;
    let optional = |name: &str| {
        pairs
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, value)| *value)
    };
    let lease_ttl_ms = match optional("--lease-ttl-ms") {
        Some(value) => value
            .parse::<u64>()
            .ok()
            .filter(|ttl| *ttl >= 100)
            .ok_or_else(|| {
                Failure::Usage("--lease-ttl-ms must be a number of at least 100.".to_owned())
            })?,
        None => 10_000,
    };
    let verifier = std::env::current_exe().map_err(|error| Failure::Read(error.to_string()))?;
    let options = molly_run::Options {
        task: required(&pairs, "--task")?.into(),
        workflow: required(&pairs, "--workflow")?.into(),
        evidence_root: required(&pairs, "--evidence")?.into(),
        verifier,
        ollama_url: pairs
            .iter()
            .find(|(name, _)| *name == "--ollama")
            .map_or("http://127.0.0.1:11434", |(_, value)| *value)
            .to_owned(),
        state_root: optional("--state").unwrap_or(".molly/runs").into(),
        run_id: optional("--run-id").map(str::to_owned),
        lease_ttl_ms,
    };
    let summary = match molly_run::run(&options) {
        Ok(summary) => summary,
        // Another live process holds this run, or this one lost its lease: exit 4.
        Err(molly_run::RunError::Lease(error)) => {
            let mut document =
                serde_json::json!({"error": error.code(), "message": error.to_string()});
            if let molly_run::durable::LeaseError::AlreadyLeased {
                holder,
                expires_at_ms,
            } = &error
            {
                document["holder"] = holder.clone();
                document["expires_at_ms"] = serde_json::json!(expires_at_ms);
            }
            return Ok((document.to_string(), 4));
        }
        Err(error) => return Err(Failure::Read(error.to_string())),
    };
    let document = serde_json::json!({
        "run_id": summary.run_id,
        "verdict": summary.verdict,
        "evidence": summary.evidence,
        "attempts": summary.attempts,
        "failed_attempts": summary.failed_attempts,
        "model_requests": summary.model_requests,
        "prompt_tokens": summary.prompt_tokens,
        "completion_tokens": summary.completion_tokens,
        "wall_ms": summary.wall_ms,
        "epoch": summary.epoch,
        "resumed": summary.resumed,
        "replayed": summary.replayed,
        "state": summary.state,
    });
    let code = match summary.verdict.as_str() {
        "PASS" => 0,
        "FAIL" => 1,
        _ => 3,
    };

    Ok((document.to_string(), code))
}
