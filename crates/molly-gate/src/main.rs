//! `molly-gate`: see [`molly_gate::cli`].

use std::io::Write;

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let outcome = molly_gate::cli::run(&words);
    if let Some(document) = &outcome.stdout {
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "{document}");
    }
    if !outcome.stderr.is_empty() {
        let _ = std::io::stderr()
            .lock()
            .write_all(outcome.stderr.as_bytes());
    }
    std::process::exit(outcome.code);
}
