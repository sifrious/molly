//! The `greet` command: parse the arguments, print the greeting, exit 2 on a usage error.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match greet::parse_args(&args) {
        Ok(options) => {
            print!("{}", greet::render(&options));
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("greet: {message}\n{}", greet::USAGE);
            ExitCode::from(2)
        }
    }
}
