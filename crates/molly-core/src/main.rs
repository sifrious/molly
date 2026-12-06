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
