//! `molly-core serve` answers eight connections at the same time. This is the one test that
//! waits for the real deadline of five seconds. `src/dashboard/tests.rs` tests the rest with
//! a short one.

mod support;

use std::io::{ErrorKind, Read as _, Write as _};
use std::net::TcpStream;
use std::process::Command;
use std::time::{Duration, Instant};

use support::dashboard::Dashboard;

/// How long the dashboard keeps a client that sends `start`, and then `piece` every second.
fn kept(address: &str, start: &str, piece: &str) -> Duration {
    let started = Instant::now();
    let mut stream = TcpStream::connect(address).expect("connect");
    stream.write_all(start.as_bytes()).expect("write");
    let second = Some(Duration::from_secs(1));
    stream.set_read_timeout(second).expect("timeout");
    while started.elapsed() < Duration::from_secs(60) {
        if stream.write_all(piece.as_bytes()).is_err() {
            break;
        }
        match stream.read(&mut [0; 1]) {
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            _ => break,
        }
    }
    started.elapsed()
}

#[test]
fn eight_clients_that_do_nothing_stall_the_dashboard_for_five_seconds() {
    let nowhere = ["--state", "/nonexistent", "--evidence", "/nonexistent"];
    let dashboard = Dashboard::start(
        Command::new(env!("CARGO_BIN_EXE_molly-core"))
            .arg("serve")
            .args(nowhere)
            .env("MOLLY_HOME", "/nonexistent"),
    );
    let address = dashboard.address.as_str();
    let header = "GET / HTTP/1.1\r\nHost: localhost\r\n";
    let five_seconds = Duration::from_secs(5);
    std::thread::scope(|scope| {
        let started = Instant::now();
        let mut slow = vec![
            scope.spawn(move || kept(address, "", "G")),
            scope.spawn(move || kept(address, header, "X")),
        ];
        slow.extend((0..6).map(|_| scope.spawn(move || kept(address, "", ""))));
        std::thread::sleep(Duration::from_secs(1));
        assert!(dashboard.get("/healthz").ends_with("\r\n\r\nok\n"));
        let waited = started.elapsed();
        assert!(waited >= five_seconds, "the ninth waited {waited:?}");
        for client in slow {
            let kept = client.join().expect("client");
            assert!(kept >= five_seconds, "closed after {kept:?}");
            assert!(kept < 3 * five_seconds, "closed after {kept:?}");
        }
    });
}
