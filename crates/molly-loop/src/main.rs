//! `molly-loop`: the records and the facilitator for a caller that is not written in Rust.
//!
//! Every command reads one JSON document from standard input and prints one. The exit code is
//! 0 for an answer, 1 for a document that was refused and 2 for a usage error.

use molly_loop::command::{COMMANDS, answer, refused};
use std::io::Read;
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [command] = &arguments[..] else {
        return usage();
    };
    let mut input = String::new();
    if let Err(error) = std::io::stdin().read_to_string(&mut input) {
        println!("{}", refused(&error.to_string().into()));
        return ExitCode::from(1);
    }
    match answer(command, &input) {
        None => usage(),
        Some(Err(error)) => {
            println!("{}", refused(&error));
            ExitCode::from(1)
        }
        Some(Ok(value)) => {
            println!("{value}");
            ExitCode::SUCCESS
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("Usage: molly-loop <command> < input.json\n\n{COMMANDS}");
    ExitCode::from(2)
}
