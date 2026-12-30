//! `molly-core`: Molly's ported capabilities behind one command.
//!
//! The Laravel package calls `molly-core call` over the `molly-core/1` contract when
//! `MOLLY_RUST_CORE` names this binary, and runs its own PHP code when it does not or
//! when a call fails. Output for each capability matches the PHP implementation.

mod bloom_contract;
mod clever_cli;
mod command_options;
mod command_output;
mod contract;
mod dashboard;
mod demo;
mod git_checkout;
mod knowledge_cli;
mod knowledge_revision;
mod knowledge_status;
mod pipeline;
mod runs;
mod seams_cli;
mod settings_cli;
mod standalone_task;
mod swarf_handoff;
mod task_journal;
mod term_render;
mod workspace;

use std::io::{self, Read};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "Usage:
  molly-core call                                  Read one molly-core/1 request on stdin, print one result.
  molly-core capabilities --json                   List the capabilities this binary serves.
  molly-core clever line-count --profile <profile> <path|->
  molly-core clever scan|owned-diff|welds|lonely-files|hotspots --enable [--json] [--root <dir>] [--report <file>]
                 [--app-name <name>] [--environment <name>] [--package-version <version>]
                 [--owned-path <p>]... [--owned-extension <e>]... [--weld-path <p>]... [--facade <name>]...
                 [--exclude <dir>]... [--max-sites <n>] [--lonely-min-lines <n>] [--lonely-limit <n>]
                 [--churn-since <date, empty for all history>] [--churn-limit <n>]
                                                   Run Clever's probes and write the report PHP's clever:* commands write.
                                                   Exit 0 ok or skipped, 1 a probe error or Clever not enabled.
  molly-core verify --repo <dir> --base <sha> --candidate-base <sha> --task <task.json> --diff <file> --out <dir>
  molly-core verify --red --repo <dir> --base <sha> --task <task.json> --out <dir>
                 [--state <dir>] [--origin <dir>]
                                                   RED: the task's commands on the unpatched base. Exit 0 for a
                                                   meaningful RED, 1 when refused, 3 when nothing ran.
                    [--state <dir>] [--origin <dir>]
  molly-core run --task <task.json> --workflow <workflow.yaml> --evidence <dir> [--ollama <url>]
                 [--run-id <id>] [--state <dir>] [--lease-ttl-ms <ms>] [--consent <consent.json>]
                 [--knowledge <sqlite>] [--workspace-id <id>] [--loop <loop.json>] [--private-preflight true]
                 [--tracker linear --tracker-issue <KEY> [--tracker-url <url>] [--tracker-token-env <VAR>]]
                                                   Same --run-id resumes a killed run or replays a finished one.
                                                   The knowledge store is --knowledge, else MOLLY_KNOWLEDGE_STORE
                                                   (both must exist), else knowledge.sqlite above --state, else
                                                   MOLLY_HOME/knowledge.sqlite. With a store, the prompt gets every
                                                   graph and the reusable structures they hold. A graph workflow
                                                   without a store or a graph is refused before any model call.
                                                   A task with a workflow section stops after RED and its frozen
                                                   contract with AWAITING_APPROVAL (exit 3) until --consent approves
                                                   that contract; a refused consent exits 2.
                                                   With --loop, the loop's records decide first. Unless the next
                                                   step is the fix, nothing starts and the exit is 7 with what is
                                                   open. A finished run writes loop-result.json to its evidence.
                 [--demo]                          Print the run's stages as plain text instead of JSON.
  molly-core show <run-id> [--state <dir>] [--evidence <dir>] [--json]
                                                   One persisted run's stages, from its journal and evidence.
  molly-core state quarantine <folder> [--state <dir>]
                                                   Move a folder of the state root to <state>/.quarantine/, so no
                                                   run reads it. Refuses anything not directly in the state root.
  molly-core serve [--state <dir>] [--evidence <dir>] [--port <n, default 8790>] [--addr <loopback ip>] [--private-status <file>]
                                                   Local Control Room web UI and loopback JSON API (loopback only).
  molly-core loop <command> < input.json           The loop's records: change, start, add, check, next, triage, digest,
                                                   flags and open. Reads one JSON document, prints one, and starts no
                                                   model. Exit 0 an answer, 1 a refused document. See docs/rust/loop.md.
  molly-core knowledge index <application|framework-docs|work> [--store <path>] [--workspace <dir>]
                 [--workspace-id <id>] [--package <name>] [--docs <dir>] [--state <dir>] [--evidence <dir>]
                                                   Write one of the three graphs into the SQLite knowledge store.
                                                   application reads the files on disk, also uncommitted ones.
  molly-core knowledge index application --revision <sha> [--ref <name>] [--previous <sha>] [--store <path>]
                 [--workspace <dir>] [--workspace-id <id>]
                                                   Index exactly the files of a commit, never the files on disk.
                                                   Does nothing when the store already holds that commit.
  molly-core knowledge status [--store <path>] [--workspace <dir>] [--workspace-id <id>] [--expect <sha>]
                                                   Read-only: which revision each graph holds, as JSON. With --expect,
                                                   application.current says whether it is exactly that commit.
  molly-core knowledge history [--store <path>] [--workspace <dir>] [--workspace-id <id>] [--limit <n, default 10>]
                 [--files <n, default 200>]        Read-only: what the last application indexes changed, as JSON.
  molly-core knowledge pack --request <request.json> [--store <path>] [--json]
                                                   Read-only: compile a three-graph evidence pack. Exit 0 ok, 3 blockers.
  molly-core ask --request <ask.json> [--store <path>] [--workspace <dir>] [--package-root <dir>] [--json]
                                                   Read-only: compile the Ask pack, evaluate abstention, and check a
                                                   supplied candidate answer's citations. Exit 0 grounded, 3 abstained/rejected.
                                                   A request with seams adds draft-only seam guidance for the project in
                                                   --workspace (default: the working directory); exit 3 when it is blocked.
  molly-core mcp [--workspace <dir>] [--package-root <dir>] [--database <sqlite>] [--knowledge <sqlite>] [--tuitor-packs <dir>]
                                                   Serve the read-only Molly MCP tools over stdio (newline-delimited
                                                   JSON-RPC), the same listing as php artisan mcp:start molly.
                                                   molly_plan, molly_task and molly_verify stay on the PHP server.
  molly-core seams list [--workspace <dir>] [--package-root <dir>] --json
                                                   Read-only: the instruction packs and the catalogue, like molly:seam list.
  molly-core seams show [--seam <id> | <id>] [--workspace <dir>] [--package-root <dir>] --json
                                                   A pack ID prints molly:seam inspect; a catalogue ID prints its coverage.
  molly-core seams coverage [--seam <id>] [--family <id>] [--workspace <dir>] [--package-root <dir>] --json
                                                   Read-only: the seam coverage projection. Exit 1 unless its status is pass.
  molly-core settings [--json] [--agent <name>] [--model <name>] [--max-attempts <n>] [--timeout <s>] [--test-timeout <s>]
                                                   Like molly:settings: the defaults with the saved values on top, and the
                                                   effective values. MOLLY_AGENT and MOLLY_LOCAL_MODEL fill the agent and model.
  molly-core settings-set --patch <json> [--json]
                                                   Like molly:settings-set: merge a JSON object into MOLLY_HOME/settings.json.
  molly-core pipeline <sqlite>                    Apply one trusted local handoff command from stdin.
  molly-core pipeline-review-hold <private-root>  Record an OS-owner pre-push rejection; cannot authorize retries.
  molly-core pipeline-review-send-back <private-root>
                                                   Send the exact held candidate back for one fresh attempt with reviewer notes.
  molly-core journal [task] [--project] [--workspace <dir>] [--database <sqlite>] [--json]
                                                   Like molly:journal: write the task journal, or with --project the project
                                                   journal and glossary, under <workspace>/.molly. Reads the database read-only.
  molly-core workspace daemon --state <dir>        Run the one local workspace authority for <dir>, on <dir>/workspace.sock.
  molly-core workspace start --state <dir> --name <name> [--kind terminal|task|service] [--cwd <dir>] [--worktree <dir>]
                 [--cols <n>] [--rows <n>] [--max-scrollback-bytes <n>] [--ready-pattern <text>] [--ready-timeout-ms <n>]
                 [--depends-on <name>]... [--token <token>] [--json] -- <command> [args...]
  molly-core workspace attach --state <dir> --name <name> [--snapshot] [--follow-ms <n>] [--token <token>] [--json]
  molly-core workspace input --state <dir> --name <name> --data <text> [--token <token>] [--json]
  molly-core workspace resize --state <dir> --name <name> --cols <n> --rows <n> [--token <token>] [--json]
  molly-core workspace signal --state <dir> --name <name> --signal <INT|TERM|KILL> [--token <token>] [--json]
  molly-core workspace restart|cancel --state <dir> --name <name> [--ready-timeout-ms <n>] [--token <token>] [--json]
  molly-core workspace status|journal --state <dir> [--name <name>] [--token <token>] [--json]
  molly-core workspace shutdown --state <dir> [--token <token>] [--json]
                                                   Sessions on real terminals that outlive their clients. Exit 0 done,
                                                   1 refused or no authority. See docs/rust/native-workspace.md.
  molly-core render --scene <evidence-dag|code-trace|molly-status> [--events <path|->]
                 [--mode <ansi|reduced-motion|colorless|plain|json>] [--width <cols>] [--height <rows>]
                 [--tick-ms <ms>] [--seed <n>] [--keys <k1,k2,...>] [--burst-budget <n>] [--cache-off]
                 [--backend <native|name>] [--adapter <name>=<program>] [--replay-check]
                                                   Draw one terminal frame from workspace events, or the built-in sample.
  molly-core demo [--workspace <dir>] [--target php|rust] [--json] [--render]
                                                   Like molly:demo: write the greeting demo files in a committed Git
                                                   checkout and save the demo-greeting task in .molly/tasks. --render
                                                   also draws the steps as an evidence-dag frame.
  molly-core bloom-contract <task> --workspace-id <uuid> --branch <branch> --base-sha <sha> [--workspace <dir>]
                 [--database <sqlite>] [--owner <owner>] [--name <name>] [--acceptance-test-id <uuid>] [--json]
                                                   Like molly:bloom-contract: print the molly.task_contract.v1 contract and
                                                   write .molly/bloom-contract.json. The task comes from the application
                                                   database when it holds it, else from .molly/tasks.
  molly-core swarf-handoff intake --input <handoff.json> [--workspace <dir>] [--before-screenshot <png>]...
                 [--state <dir>] [--outbox <dir>] [--bundle <dir>] [--json]
  molly-core swarf-handoff verify-return --input <handoff.json> --patch <patch.json> [--workspace <dir>]
                 [--before-screenshot <png>]... [--after-screenshot <png>] [--state <dir>] [--outbox <dir>]
                 [--bundle <dir>] [--json]
  molly-core swarf-handoff interrupt|resume|cancel|retry --state <dir> --key <idempotency_key> [--outbox <dir>]
                 [--bundle <dir>] [--json]
  molly-core swarf-handoff verify-bundle --bundle <dir> [--state <dir>] [--json]
                                                   Gate a Swarf comment handoff, verify the returned patch, and check a
                                                   bundle against its receipt. Exit 0 accepted, verified or valid,
                                                   1 refused or invalid. See docs/rust/swarf-handoff.md.
  molly-core turn ...                              Refused: message turns are not built (stop refused, turn_not_built, exit 2).
  molly-core --version";

enum Failure {
    Usage(String),
    Read(String),
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    if let ["mcp", rest @ ..] = args.as_slice() {
        // Serves until stdin closes: the JSON-RPC responses are the output, so nothing is printed after.
        return match molly_mcp::cli::run(rest) {
            Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
            Err(message) => {
                eprintln!("{message}\n\n{USAGE}");
                ExitCode::from(2)
            }
        };
    }

    match run(&args) {
        Ok((output, code)) => {
            // A command that failed without --json has already written its message on stderr.
            if !output.is_empty() {
                println!("{output}");
            }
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
        ["verify", "--red", rest @ ..] => verify_red(rest),
        ["clever", "scan", rest @ ..] => clever(clever_cli::scan(rest)),
        ["clever", word, rest @ ..]
            if molly_complexity::ProbeKind::from_command(word).is_some() =>
        {
            match molly_complexity::ProbeKind::from_command(word) {
                Some(kind) => clever(clever_cli::probe(kind, rest)),
                None => Err(Failure::Usage("Unknown command.".to_owned())),
            }
        }
        ["verify", rest @ ..] => verify(rest),
        ["run", rest @ ..] => run_task(rest),
        ["show", id, rest @ ..] => show(id, rest),
        ["serve", rest @ ..] => serve(rest),
        ["loop", command] => loop_records(command),
        ["knowledge", "index", kind, rest @ ..] => knowledge_index(kind, rest),
        ["state", "quarantine", folder, rest @ ..] => quarantine(folder, rest),
        ["knowledge", "status", rest @ ..] => knowledge_status(rest),
        ["knowledge", "history", rest @ ..] => knowledge_history(rest),
        ["knowledge", "pack", rest @ ..] => knowledge(knowledge_cli::knowledge_pack, rest),
        ["ask", rest @ ..] => knowledge(knowledge_cli::ask, rest),
        ["seams", rest @ ..] => seams_cli::run(rest).map_err(|usage| Failure::Usage(usage.0)),
        ["settings", rest @ ..] => settings_cli::settings(rest).map_err(Failure::Usage),
        ["settings-set", rest @ ..] => settings_cli::settings_set(rest).map_err(Failure::Usage),
        ["journal", rest @ ..] => task_journal::run(rest).map_err(Failure::Usage),
        ["pipeline-capabilities"] => Ok((r#"{"local_model_slot":true,"local_model_slots":true,"triaged_retry":true,"ci_batch":true,"review_send_back":true}"#.to_owned(), 0)),
        ["pipeline", database] => pipeline::run(database).map_err(Failure::Usage),
        ["pipeline-review-hold", root] => pipeline::review_hold(root).map_err(Failure::Usage),
        ["pipeline-review-send-back", root] => {
            pipeline::run_private_review_send_back(root).map_err(Failure::Usage)
        }
        ["workspace", rest @ ..] => workspace::run(rest).map_err(Failure::Usage),
        ["render", rest @ ..] => term_render::cli::run(rest).map_err(Failure::Usage),
        ["demo", rest @ ..] => demo::run(rest).map_err(Failure::Usage),
        ["bloom-contract", rest @ ..] => bloom_contract::run(rest).map_err(Failure::Usage),
        ["swarf-handoff", rest @ ..] => swarf_handoff::run(rest).map_err(Failure::Usage),
        ["turn", ..] => Ok((
            serde_json::json!({
                "stop": "refused",
                "reason": contract::TURN_UNSUPPORTED,
                "message": "molly-core turn is not built: this binary answers no message turn. capabilities --json says message_turn 0.",
            })
            .to_string(),
            2,
        )),
        _ => Err(Failure::Usage("Unknown command.".to_owned())),
    }
}

/// `molly-core loop`: the commands of `molly-loop`, for a caller that runs only this binary.
fn loop_records(command: &str) -> Result<(String, u8), Failure> {
    use molly_loop::command::{COMMANDS, answer, refused};

    let unknown = || Failure::Usage(format!("The loop commands are:\n{COMMANDS}"));
    if !COMMANDS
        .lines()
        .any(|line| line.split_whitespace().next() == Some(command))
    {
        return Err(unknown());
    }
    let input = String::from_utf8(read_stdin()?)
        .map_err(|error| Failure::Read(format!("The input is not UTF-8: {error}")))?;

    match answer(command, &input) {
        None => Err(unknown()),
        Some(Ok(value)) => Ok((value.to_string(), 0)),
        Some(Err(error)) => Ok((refused(&error).to_string(), 1)),
    }
}

/// Maps a Clever command's errors onto the usual exit codes.
fn clever(result: Result<(String, u8), clever_cli::CliError>) -> Result<(String, u8), Failure> {
    result.map_err(|error| match error {
        clever_cli::CliError::Usage(message) => Failure::Usage(message),
        clever_cli::CliError::Failed(message) => Failure::Read(message),
    })
}

/// Runs a read-only knowledge command, mapping its errors onto the usual exit codes.
fn knowledge(command: knowledge_cli::CliCommand, args: &[&str]) -> Result<(String, u8), Failure> {
    command(args).map_err(|error| match error {
        knowledge_cli::CliError::Usage(message) => Failure::Usage(message),
        knowledge_cli::CliError::Input(message) => Failure::Read(message),
    })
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

/// The flag that was typed, without a value after `=`. That value can have a password in it.
fn name_of(arg: &str) -> &str {
    arg.split('=').next().unwrap_or(arg)
}

/// Read `--name value` pairs. Every flag must be one of `allowed`, and none may repeat.
fn flags<'a>(args: &[&'a str], allowed: &[&str]) -> Result<Vec<(&'a str, &'a str)>, Failure> {
    let mut pairs = Vec::new();

    for pair in args.chunks(2) {
        let [name, value] = pair else {
            return Err(Failure::Usage(format!(
                "{} needs a value.",
                name_of(pair[0])
            )));
        };

        if !allowed.contains(name) || pairs.iter().any(|(known, _)| known == name) {
            return Err(Failure::Usage(format!(
                "Unexpected flag {}.",
                name_of(name)
            )));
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
            "--state",
            "--origin",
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
    let tools = tool_settings(&pairs)?;
    let scratch = molly_verify::scratch_dir("verify");

    std::fs::create_dir_all(&scratch).map_err(|error| Failure::Read(error.to_string()))?;
    // A verifier that was killed left its directory behind. Only the ones of gone processes go.
    molly_verify::remove_stale_scratch();

    let request = molly_verify::Request {
        repo: std::path::Path::new(required(&pairs, "--repo")?),
        frozen_base: required(&pairs, "--base")?,
        candidate_base: required(&pairs, "--candidate-base")?,
        diff: &diff,
        task: &task,
        scratch: &scratch,
        tools: &tools,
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

    Ok((document.to_string(), verdict.outcome.exit_code()))
}

/// The tool directories that the verifier may use, for a candidate and for the base alike.
fn tool_settings(pairs: &[(&str, &str)]) -> Result<molly_verify::ToolSettings, Failure> {
    // The tool directories come from the settings of the person who runs Molly, never from
    // the task: `verifier.path_dirs`, checked by the verifier before any command runs.
    Ok(molly_verify::ToolSettings {
        path_dirs: settings_text()
            .map(|text| molly_verify::path_dirs_of_settings(&text))
            .transpose()
            .map_err(Failure::Read)?
            .unwrap_or_default(),
        state_root: pairs
            .iter()
            .find(|(name, _)| *name == "--state")
            .map(|(_, value)| std::path::PathBuf::from(value)),
        // The repository the run started from, when `--repo` is its frozen copy.
        fenced: pairs
            .iter()
            .filter(|(name, _)| *name == "--origin")
            .map(|(_, value)| std::path::PathBuf::from(value))
            .collect(),
    })
}

/// `molly-core verify --red`: the independent verifier runs the commands of the task on the
/// unpatched base (MME-9517). The verdict is written to `red-verdict.json` in `--out` and printed.
/// Exit 0 when the protected tests fail meaningfully, 1 when the RED is refused (the base passes,
/// does not build, or only unprotected tests fail), and 3 when nothing could run.
fn verify_red(args: &[&str]) -> Result<(String, u8), Failure> {
    let pairs = flags(
        args,
        &["--repo", "--base", "--task", "--out", "--state", "--origin"],
    )?;
    let tools = tool_settings(&pairs)?;
    let task_path = required(&pairs, "--task")?;
    let task: molly_verify::Task = serde_json::from_slice(
        &std::fs::read(task_path)
            .map_err(|error| Failure::Read(format!("{task_path}: {error}")))?,
    )
    .map_err(|error| Failure::Read(format!("{task_path}: {error}")))?;
    let out = std::path::PathBuf::from(required(&pairs, "--out")?);
    let scratch = molly_verify::scratch_dir("red");

    std::fs::create_dir_all(&scratch).map_err(|error| Failure::Read(error.to_string()))?;
    molly_verify::remove_stale_scratch();

    let request = molly_verify::BaseRequest {
        repo: std::path::Path::new(required(&pairs, "--repo")?),
        frozen_base: required(&pairs, "--base")?,
        task: &task,
        scratch: &scratch,
        tools: &tools,
    };
    let red = molly_verify::verify_red(&request);
    let document = red.to_json(&request);
    let _ = std::fs::remove_dir_all(&scratch);

    std::fs::create_dir_all(&out).map_err(|error| Failure::Read(error.to_string()))?;
    std::fs::write(
        out.join("red-verdict.json"),
        serde_json::to_vec_pretty(&document).unwrap_or_default(),
    )
    .map_err(|error| Failure::Read(error.to_string()))?;

    Ok((document.to_string(), red.reason.exit_code()))
}

/// The opt-in Linear tracker (MME-9531). Off unless `--tracker linear` is given. The token
/// comes from the environment (`LINEAR_API_KEY`, or the variable named by
/// `--tracker-token-env`) and is never accepted on the command line.
fn tracker_config(
    pairs: &[(&str, &str)],
) -> Result<Option<molly_run::tracker::TrackerConfig>, Failure> {
    let optional = |name: &str| {
        pairs
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, value)| *value)
    };
    match optional("--tracker") {
        None => {
            if ["--tracker-issue", "--tracker-url", "--tracker-token-env"]
                .iter()
                .any(|flag| optional(flag).is_some())
            {
                return Err(Failure::Usage(
                    "--tracker linear is needed to use the other --tracker flags.".to_owned(),
                ));
            }
            Ok(None)
        }
        Some("linear") => {
            let issue = optional("--tracker-issue").ok_or_else(|| {
                Failure::Usage(
                    "--tracker linear needs --tracker-issue (such as MME-123).".to_owned(),
                )
            })?;
            let variable = optional("--tracker-token-env").unwrap_or("LINEAR_API_KEY");
            let token = std::env::var(variable)
                .ok()
                .filter(|token| !token.trim().is_empty())
                .ok_or_else(|| {
                    Failure::Usage(format!(
                        "--tracker linear needs a token in the {variable} environment variable."
                    ))
                })?;
            let url = optional("--tracker-url")
                .unwrap_or("https://api.linear.app/graphql")
                .to_owned();
            if let Some(error) = molly_run::tracker::tracker_url_error(&url) {
                return Err(Failure::Usage(format!("--tracker-url: {error}")));
            }
            let loaded = molly_run::tracker::load_codename_map().map_err(Failure::Usage)?;
            if loaded.missing {
                eprintln!(
                    "tracker.warn: no Linear scrub map (empty or missing); posted bodies will not substitute private names"
                );
            }
            Ok(Some(molly_run::tracker::TrackerConfig::new(
                url,
                issue.to_owned(),
                token,
                loaded.names,
            )))
        }
        Some(other) => Err(Failure::Usage(format!(
            "Unknown tracker {other:?}; only linear is supported."
        ))),
    }
}

/// `molly-core state quarantine <folder>`: move a run folder out of the ledger, to
/// `<state>/.quarantine/<name>` (with `-2`, `-3`... when that is taken). Only a real folder
/// directly in the state root is moved: no link, no hidden folder of Molly's own, nothing
/// deeper or elsewhere.
fn quarantine(folder: &str, args: &[&str]) -> Result<(String, u8), Failure> {
    let pairs = flags(args, &["--state"])?;
    let state_arg = pairs
        .iter()
        .find(|(name, _)| *name == "--state")
        .map_or(".molly/runs", |(_, value)| *value);
    let refuse = |why: String| Failure::Read(format!("state quarantine: {why}"));
    let state = std::fs::canonicalize(state_arg)
        .map_err(|error| refuse(format!("the state root {state_arg}: {error}")))?;
    let given =
        std::path::absolute(folder).map_err(|error| refuse(format!("{folder}: {error}")))?;
    let metadata =
        std::fs::symlink_metadata(&given).map_err(|error| refuse(format!("{folder}: {error}")))?;
    if !metadata.is_dir() {
        return Err(refuse(format!(
            "{folder} is not a folder (a link is not moved)"
        )));
    }
    let name = given
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let parent = given
        .parent()
        .and_then(|parent| std::fs::canonicalize(parent).ok());
    if parent.as_deref() != Some(state.as_path()) || name.is_empty() || name.starts_with('.') {
        return Err(refuse(format!(
            "{folder} is not a run folder directly in the state root {}",
            state.display()
        )));
    }
    if let Some(why) = molly_run::budget::quarantine_refusal(&state, &state.join(&name)) {
        return Err(refuse(why));
    }
    let aside = state.join(".quarantine");
    std::fs::create_dir_all(&aside).map_err(|error| refuse(error.to_string()))?;
    let mut target = aside.join(&name);
    let mut number = 2;
    while std::fs::symlink_metadata(&target).is_ok() {
        target = aside.join(format!("{name}-{number}"));
        number += 1;
    }
    std::fs::rename(state.join(&name), &target).map_err(|error| refuse(error.to_string()))?;
    Ok((
        serde_json::json!({"quarantined": state.join(&name), "to": target}).to_string(),
        0,
    ))
}

/// What `molly-core run` says on stderr when it runs without `--handoff`.
const NO_GATE: &str = "molly-core run: no gate ran. Without --handoff, molly-gate checked no test lock and no decision, and the run may ask only the workflow's local Ollama.";

/// `molly-core run`: one task end to end. Exit 0 only when the verifier said PASS, 1 for
/// FAIL, 3 for NOT_RUN, REVIEW_REQUIRED, RED_NOT_PROVEN or AWAITING_APPROVAL, 4 when another
/// process holds the run's lease or this one lost it, and 2 with a JSON error when `--consent`
/// is refused before anything starts.
/// FAIL, 3 for NOT_RUN or REVIEW_REQUIRED, and 4 when another process holds the run's
/// lease or this one lost it.
/// molly-settings `usage.allow_metered`, read from `settings.json` in the Molly home
/// (`MOLLY_HOME`, else `~/.molly`). Read only: nothing is created. False when the file is
/// missing or is not settings.
fn allow_metered() -> bool {
    settings_text()
        .and_then(|text| molly_settings::from_overrides_text(&text).ok())
        .is_some_and(|settings| molly_settings::allow_metered(&settings))
}

/// The Molly home (`MOLLY_HOME`, else `~/.molly`): the folder of `settings.json`. Nothing is
/// created.
fn molly_home() -> Option<std::path::PathBuf> {
    let molly_home = std::env::var("MOLLY_HOME").ok();
    let home = std::env::var("HOME").ok();
    let userprofile = std::env::var("USERPROFILE").ok();
    let temp_dir = std::env::temp_dir();
    let temp_dir = temp_dir.to_string_lossy();
    let path = molly_settings::settings_path(&molly_settings::HomeEnv {
        molly_home: molly_home.as_deref(),
        home: home.as_deref(),
        userprofile: userprofile.as_deref(),
        temp_dir: &temp_dir,
    });
    std::path::Path::new(&path)
        .parent()
        .map(std::path::Path::to_path_buf)
}

/// The text of `settings.json` in the Molly home (`MOLLY_HOME`, else `~/.molly`), or `None`
/// when there is none. Read only: nothing is created.
fn settings_text() -> Option<String> {
    let molly_home = std::env::var("MOLLY_HOME").ok();
    let home = std::env::var("HOME").ok();
    let userprofile = std::env::var("USERPROFILE").ok();
    let temp_dir = std::env::temp_dir();
    let temp_dir = temp_dir.to_string_lossy();
    let path = molly_settings::settings_path(&molly_settings::HomeEnv {
        molly_home: molly_home.as_deref(),
        home: home.as_deref(),
        userprofile: userprofile.as_deref(),
        temp_dir: &temp_dir,
    });
    std::fs::read_to_string(path).ok()
}

fn run_task(args: &[&str]) -> Result<(String, u8), Failure> {
    let demo = args.contains(&"--demo");
    let args: Vec<&str> = args
        .iter()
        .copied()
        .filter(|arg| *arg != "--demo")
        .collect();
    let args = args.as_slice();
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
            "--consent",
            "--tracker",
            "--tracker-issue",
            "--tracker-url",
            "--tracker-token-env",
            "--handoff",
            "--routing",
            "--loop",
            "--private-preflight",
            "--knowledge",
            "--workspace-id",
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
        None => 60_000,
    };
    // The providers this run may contact, whatever its files name: MOLLY_PROVIDERS of this
    // process, else of the Molly env file. A value that is not a list of providers, or an env
    // file that cannot be read, stops here: it never means that every provider is allowed.
    let allow_list = molly_run::wiring::AllowList::from_env()
        .map_err(|error| Failure::Read(error.to_string()))?;
    let verifier = std::env::current_exe().map_err(|error| Failure::Read(error.to_string()))?;
    // The loop runs git and the verifier in other directories, so relative paths are
    // resolved against the caller's directory once, here.
    let absolute = |path: &str| {
        std::path::absolute(path).map_err(|error| Failure::Read(format!("{path}: {error}")))
    };
    let state_arg = optional("--state").unwrap_or(".molly/runs");
    let evidence_arg = required(&pairs, "--evidence")?;
    let options = molly_run::Options {
        task: absolute(required(&pairs, "--task")?)?,
        workflow: absolute(required(&pairs, "--workflow")?)?,
        evidence_root: absolute(evidence_arg)?,
        verifier,
        ollama_url: pairs
            .iter()
            .find(|(name, _)| *name == "--ollama")
            .map_or("http://127.0.0.1:11434", |(_, value)| *value)
            .to_owned(),
        state_root: absolute(state_arg)?,
        run_id: optional("--run-id").map(str::to_owned),
        lease_ttl_ms,
        tracker: tracker_config(&pairs)?,
        consent: optional("--consent").map(absolute).transpose()?,
    };
    // The loop decides first: until its earlier steps are complete, nothing else is read or asked.
    let loop_gate = optional("--loop")
        .map(|path| molly_run::loop_gate::LoopGate::read(Path::new(path)))
        .transpose()
        .map_err(|error| Failure::Read(error.to_string()))?;
    if let Some(gate) = &loop_gate {
        let refusal = gate
            .refusal(&options.task)
            .map_err(|error| Failure::Read(error.to_string()))?;
        if let Some(document) = refusal {
            return Ok((document.to_string(), molly_run::loop_gate::REFUSED_EXIT));
        }
    }
    if let Some(value) = optional("--private-preflight") {
        if value != "true"
            || !loop_gate
                .as_ref()
                .is_some_and(molly_run::loop_gate::LoopGate::has_private_protocol)
        {
            return Err(Failure::Usage(
                "--private-preflight true requires --loop with a private protocol.".into(),
            ));
        }
        return Ok((serde_json::json!({
            "status": "private_protocol_ready",
            "model_requests": 0,
            "scope": "private sequence, writer input, and loop test locks; no execution preflight"
        }).to_string(), 0));
    }
    // The human gate (R5): a run from a hand-off starts only when the hand-off's task is the task
    // file and its test lock is a person's decision in the decisions log. A refusal is the
    // `gate_refusal` document of run-result.v1 and exit 6, before any model call.
    let handoff_path = optional("--handoff").map(absolute).transpose()?;
    let routing_path = optional("--routing").map(absolute).transpose()?;
    if routing_path.is_some() && handoff_path.is_none() {
        return Err(Failure::Usage(
            "--routing routes a hand-off: give --handoff too.".to_owned(),
        ));
    }
    if let Some(path) = &handoff_path {
        let handoff: serde_json::Value = std::fs::read(path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| serde_json::from_slice(&bytes).map_err(|error| error.to_string()))
            .map_err(|error| Failure::Read(format!("{}: {error}", path.display())))?;
        if let Err(refusal) = molly_gate::gate::check_handoff(&handoff, &options.task) {
            // The folder the gate read, so Merry can tell it from the one it audits.
            let mut document = refusal.to_json();
            document["gate_home"] = serde_json::json!(
                molly_gate::gate::this_users_gate_home()
                    .map(|home| home.to_string_lossy().into_owned())
            );
            return Ok((document.to_string(), 6));
        }
    }
    // A run from a hand-off asks the providers the route chooses. A metered one is used only
    // when molly-settings says `usage.allow_metered: true`; a settings file that is missing or
    // cannot be read allows nothing metered.
    let providers = molly_run::wiring::SystemProviders {
        ollama_url: options.ollama_url.clone(),
        allow_metered: allow_metered(),
    };
    // Without a hand-off no gate ran, so no provider beyond the workflow's local Ollama is
    // built: every other request is refused by name.
    let gated = handoff_path.is_some();
    if !gated {
        eprintln!("{NO_GATE}");
    }
    let wiring = molly_run::Wiring {
        handoff: handoff_path,
        routing: routing_path,
        providers: if gated {
            &providers
        } else {
            &molly_run::wiring::NoProviders
        },
        allow_metered: gated && providers.allow_metered,
        allow_list,
        resolve_pin: &molly_gate::gate::resolve_pin,
        ledger_index: molly_home()
            .filter(|home| home.is_dir())
            .map(|home| home.join("task-ledgers")),
        loop_gate: loop_gate.as_ref(),
    };
    // The knowledge store of this run: pinned by --knowledge or MOLLY_KNOWLEDGE_STORE, else the one
    // `molly-core knowledge` writes beside the state root, else the one in MOLLY_HOME.
    let result = if loop_gate
        .as_ref()
        .is_some_and(molly_run::loop_gate::LoopGate::has_private_protocol)
    {
        molly_run::run_wired(&options, None, &wiring)
    } else {
        let pinned_store = optional("--knowledge").map(absolute).transpose()?;
        let environment_store = std::env::var_os("MOLLY_KNOWLEDGE_STORE")
            .filter(|value| !value.is_empty())
            .map(std::path::PathBuf::from);
        let home_dir = std::env::var_os("MOLLY_HOME")
            .filter(|value| !value.is_empty())
            .map(std::path::PathBuf::from);
        let store = molly_run::resolve_store(
            pinned_store.as_deref(),
            environment_store.as_deref(),
            &absolute(&workspace_store(Some(state_arg)).to_string_lossy())?,
            home_dir.as_deref(),
            optional("--workspace-id"),
        )
        .map_err(|error| Failure::Read(error.to_string()))?;
        molly_run::run_resolved(&options, &store, &wiring)
    };
    let summary = match result {
        Ok(summary) => summary,
        // Another live process holds this run, or this one lost its lease: exit 4.
        Err(molly_run::RunError::Lease(error)) => {
            let (document, code) = molly_run::result::lease_refusal(&error);
            return Ok((document.to_string(), code));
        }
        // A consent for another contract, or no consent at all, changed nothing: exit 2.
        Err(molly_run::RunError::Consent { code, message }) => {
            let document = serde_json::json!({"error": code, "message": message});
            return Ok((document.to_string(), 2));
        }
        // This run id worked from other records of the loop.
        Err(molly_run::RunError::Loop(document)) => {
            return Ok((document.to_string(), molly_run::loop_gate::REFUSED_EXIT));
        }
        Err(error) => return Err(Failure::Read(error.to_string())),
    };
    // The verdict stands, also when the entry for the loop cannot be written.
    if let Some(Err(error)) = loop_gate.as_ref().map(|gate| gate.report(&summary)) {
        eprintln!("loop.warn: {error}");
    }
    // A budget stop is exit 5 and carries its reason (contracts/wave0/exit-codes.json).
    let (mut document, code) = molly_run::result::run_result(&summary);
    if let Some(workflow_id) = &summary.workflow_id {
        document["workflow_id"] = serde_json::json!(workflow_id);
    }
    // A run concluded before accounting schema 2 prints what it printed then.
    if !summary.accounting.is_null() {
        document["accounting"] = summary.accounting.clone();
    }
    // The codes of the checks that ended the run before the model was asked (MME-9774).
    if !summary.preflight.is_empty() {
        document["preflight"] = serde_json::json!(summary.preflight);
    }
    let sources = dashboard::Sources {
        state: options.state_root.clone(),
        evidence: options.evidence_root.clone(),
    };
    if let Some(line) = runs::changed_patch(&sources, &summary.run_id) {
        eprintln!("{line}");
    }

    if demo {
        let text = dashboard::run_view(&sources, &summary.run_id).map_or_else(
            || format!("Molly run {}  {}", summary.run_id, summary.verdict),
            |view| dashboard::run_text(&view),
        );
        return Ok((
            format!(
                "{}\nSee it in the dashboard: molly-core serve --state {} --evidence {}\n  then open http://127.0.0.1:8790/runs/{}",
                text.trim_end(),
                state_arg,
                evidence_arg,
                summary.run_id
            ),
            code,
        ));
    }

    Ok((document.to_string(), code))
}

fn dashboard_sources(pairs: &[(&str, &str)]) -> dashboard::Sources {
    let optional = |name: &str| {
        pairs
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, value)| *value)
    };
    dashboard::Sources {
        state: optional("--state").unwrap_or(".molly/runs").into(),
        evidence: optional("--evidence").unwrap_or(".molly/evidence").into(),
    }
}

/// `molly-core show`: one run's stages as plain text (or scrubbed JSON with --json).
fn show(id: &str, args: &[&str]) -> Result<(String, u8), Failure> {
    let json = args.contains(&"--json");
    let args: Vec<&str> = args
        .iter()
        .copied()
        .filter(|arg| *arg != "--json")
        .collect();
    let pairs = flags(&args, &["--state", "--evidence"])?;
    let sources = dashboard_sources(&pairs);
    let view = dashboard::run_view(&sources, id)
        .ok_or_else(|| Failure::Read(format!("No persisted run named {id:?}.")))?;

    if let Some(line) = runs::changed_patch(&sources, id) {
        eprintln!("{line}");
    }

    Ok((
        if json {
            view.to_string()
        } else {
            dashboard::run_text(&view).trim_end().to_owned()
        },
        0,
    ))
}

/// `molly-core serve`: the read-only dashboard. Loopback only; runs until killed.
fn serve(args: &[&str]) -> Result<(String, u8), Failure> {
    let pairs = flags(
        args,
        &[
            "--state",
            "--evidence",
            "--port",
            "--addr",
            "--knowledge",
            "--workspace",
            "--ollama",
            "--private-status",
        ],
    )?;
    let sources = dashboard_sources(&pairs);
    let optional = |name: &str| {
        pairs
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, value)| *value)
    };
    let mut config = dashboard::ServeConfig::from_sources(sources);
    config.private_status = optional("--private-status").map(Into::into);
    if let Some(k) = optional("--knowledge") {
        config.knowledge = k.into();
    }
    if let Some(w) = optional("--workspace") {
        config.workspace = w.into();
    }
    if let Some(o) = optional("--ollama") {
        config.ollama_url = o.to_owned();
    }
    let address =
        dashboard::loopback(optional("--addr").unwrap_or("127.0.0.1")).ok_or_else(|| {
            Failure::Usage("--addr must be a loopback address such as 127.0.0.1 or ::1.".to_owned())
        })?;
    let port = optional("--port")
        .unwrap_or("8790")
        .parse::<u16>()
        .map_err(|_| Failure::Usage("--port must be a number from 0 to 65535.".to_owned()))?;
    dashboard::serve_with_config(std::net::SocketAddr::new(address, port), &config)
        .map_err(|error| Failure::Read(format!("serve: {error}")))?;

    Ok((String::new(), 0))
}

/// Where the knowledge commands find the store, the workspace and its id.
struct KnowledgePlace {
    store: std::path::PathBuf,
    workspace: std::path::PathBuf,
    workspace_id: String,
}

/// The knowledge store beside a state root, where `molly-core knowledge` writes it by default:
/// `knowledge.sqlite` in the folder above `--state` (`.molly/knowledge.sqlite`). `molly-core run`
/// looks there too.
fn workspace_store(state: Option<&str>) -> std::path::PathBuf {
    std::path::Path::new(state.unwrap_or(".molly/runs"))
        .parent()
        .unwrap_or_else(|| std::path::Path::new(".molly"))
        .join("knowledge.sqlite")
}

impl KnowledgePlace {
    fn new(pairs: &[(&str, &str)]) -> Self {
        use std::path::PathBuf;
        let store = option(pairs, "--store").map_or_else(
            || {
                std::env::var_os("MOLLY_KNOWLEDGE_STORE")
                    .filter(|v| !v.is_empty())
                    .map(PathBuf::from)
                    .unwrap_or_else(|| workspace_store(option(pairs, "--state")))
            },
            PathBuf::from,
        );
        let workspace = option(pairs, "--workspace")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let workspace_id = dashboard::graph_api::workspace_id_of(
            &workspace,
            option(pairs, "--workspace-id").unwrap_or(""),
        );
        Self {
            store,
            workspace,
            workspace_id,
        }
    }

    /// The JSON answer of a command that reads the store: exit 0, or 1 when it cannot be read.
    fn answer(&self, result: Result<serde_json::Value, String>) -> (String, u8) {
        let (mut value, code) = match result {
            Ok(value) => (value, 0),
            Err(error) => (serde_json::json!({"ok": false, "error": error}), 1),
        };
        value["store"] = self.store.display().to_string().into();
        (value.to_string(), code)
    }
}

fn option<'a>(pairs: &[(&str, &'a str)], name: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, value)| *value)
}

/// `molly-core knowledge status`: what the store holds for one workspace.
fn knowledge_status(args: &[&str]) -> Result<(String, u8), Failure> {
    let pairs = flags(
        args,
        &["--store", "--workspace", "--workspace-id", "--expect"],
    )?;
    let place = KnowledgePlace::new(&pairs);
    Ok(place.answer(knowledge_status::status(
        &place.store,
        &place.workspace_id,
        option(&pairs, "--expect"),
    )))
}

/// `molly-core knowledge history`: what the last application indexes changed.
fn knowledge_history(args: &[&str]) -> Result<(String, u8), Failure> {
    let pairs = flags(
        args,
        &[
            "--store",
            "--workspace",
            "--workspace-id",
            "--limit",
            "--files",
        ],
    )?;
    let number = |name: &str, default: usize| {
        option(&pairs, name).map_or(Ok(default), |text| {
            text.parse::<u32>()
                .map(|n| n as usize)
                .map_err(|_| Failure::Usage(format!("{name} must be a whole number.")))
        })
    };
    let (limit, files) = (number("--limit", 10)?, number("--files", 200)?);
    let place = KnowledgePlace::new(&pairs);
    Ok(place.answer(knowledge_status::history(
        &place.store,
        &place.workspace_id,
        limit,
        files,
    )))
}

/// `molly-core knowledge index <application|framework-docs|work>`: writes one of the three
/// graphs into the SQLite knowledge store with the same functions the dashboard's
/// `/api/graph/index*` controls call, so the Laravel and Bloom UIs can offer the same buttons.
fn knowledge_index(kind: &str, args: &[&str]) -> Result<(String, u8), Failure> {
    use std::path::PathBuf;
    let pairs = flags(
        args,
        &[
            "--store",
            "--workspace",
            "--workspace-id",
            "--package",
            "--docs",
            "--state",
            "--evidence",
            "--revision",
            "--ref",
            "--previous",
        ],
    )?;
    let optional = |name: &str| option(&pairs, name);
    let revision = optional("--revision");
    if kind != "application" && revision.is_some() {
        return Err(Failure::Usage(
            "--revision is only for knowledge index application.".to_owned(),
        ));
    }
    if revision.is_none()
        && let Some(name) = ["--ref", "--previous"]
            .into_iter()
            .find(|name| optional(name).is_some())
    {
        return Err(Failure::Usage(format!("{name} needs --revision.")));
    }
    let sources = dashboard::Sources {
        state: optional("--state").unwrap_or(".molly/runs").into(),
        evidence: optional("--evidence").unwrap_or(".molly/evidence").into(),
    };
    let KnowledgePlace {
        store,
        workspace,
        workspace_id: named,
    } = KnowledgePlace::new(&pairs);
    let workspace_id = optional("--workspace-id").unwrap_or("");
    let result = match kind {
        "application" => match revision {
            Some(revision) => {
                knowledge_revision::index_commit(&knowledge_revision::CommitRequest {
                    store: &store,
                    workspace: &workspace,
                    workspace_id: &named,
                    revision,
                    reference: optional("--ref"),
                    previous: optional("--previous"),
                })
            }
            None => dashboard::graph_api::index_workspace(&store, &workspace, workspace_id),
        },
        "framework-docs" => {
            let docs: PathBuf = optional("--docs")
                .map(PathBuf::from)
                .unwrap_or_else(|| workspace.join("docs"));
            dashboard::graph_api::index_framework_docs_from_ui(
                &store,
                &workspace,
                workspace_id,
                optional("--package").unwrap_or(""),
                &docs,
            )
        }
        "work" => dashboard::graph_api::index_work_graph_from_ui(
            &store,
            &sources,
            &workspace,
            workspace_id,
        ),
        other => {
            return Err(Failure::Usage(format!(
                "Unknown graph '{other}': use application, framework-docs, or work."
            )));
        }
    };
    match result {
        Ok(mut value) => {
            if let Some(object) = value.as_object_mut() {
                object.insert("store".to_owned(), store.display().to_string().into());
                object.insert("kind".to_owned(), kind.into());
            }
            Ok((value.to_string(), 0))
        }
        Err(message) => Ok((
            serde_json::json!({"ok": false, "kind": kind, "error": message}).to_string(),
            1,
        )),
    }
}
