//! The sandbox of macOS denies every connection, so a test that needs a database on this Mac fails
//! in it, whatever the candidate does (MME-9523). Here Pest connects to PostgreSQL with PDO before
//! each case, as a Laravel test with a database does, on a port that this test listens on. No
//! database is involved: the listener only shows whether a connection arrived.

use std::io::ErrorKind;
use std::net::TcpListener;
use std::process::Stdio;
use std::time::{Duration, Instant};

use super::*;

const STORE: &str = "tests/Feature/StoreTest.php";

/// A Pest test that connects to PostgreSQL on 127.0.0.1 before each case, and then checks the
/// calculator.
fn store_test(port: u16) -> String {
    format!(
        "<?php

use App\\Calc;

beforeEach(fn () => new PDO('pgsql:host=127.0.0.1;port={port};dbname=app_test;connect_timeout=2', 'app', 'app'));

it('stores a sum', fn () => expect(Calc::add(2, 3))->toBe(5));
"
    )
}

/// Whether a connection reached the listener before `child` ended. Each one is closed at once.
fn reached(listener: &TcpListener, child: &mut std::process::Child) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(60) {
        if listener.accept().is_ok() {
            return true;
        }
        if child.try_wait().is_ok_and(|status| status.is_some()) {
            return listener.accept().is_ok();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn a_test_that_the_sandbox_keeps_from_its_database_is_not_run() {
    let driver = Command::new("php")
        .args(["-r", "exit(extension_loaded('pdo_pgsql') ? 0 : 1);"])
        .status();
    assert!(
        driver.is_ok_and(|status| status.success()),
        "this test connects with PDO to PostgreSQL: PHP needs the extension pdo_pgsql"
    );
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("an address").port();
    let project = Project::new(
        "php-database",
        &[
            (CALC, WRONG),
            ("tests/Pest.php", "<?php\n"),
            (STORE, &store_test(port)),
            (CLASS, CLASS_TEST),
        ],
    );
    project.borrow_packages();
    let protected = [STORE, CLASS];
    let pest = ("vendor/bin/pest tests", Kind::Test);

    // The right code: only the connection stands in the way, and no code can change that.
    let verdict = project.verdict(&protected, &[pest], &add(RIGHT_LINE));
    let line = format!(
        "SQLSTATE[08006] [7] connection to server at \"127.0.0.1\", port {port} failed: Operation not permitted"
    );
    let says = format!(
        "infrastructure_unavailable: vendor/bin/pest tests could not connect because the macOS sandbox denies the network (exit 2; {line})"
    );
    assert_eq!(
        (verdict.outcome, verdict.blockers.clone()),
        (Outcome::NotRun, vec![says.clone()]),
        "{:?}",
        verdict.commands
    );
    assert_eq!(verdict.isolation["mode"], "macos-seatbelt");
    assert_eq!(verdict.isolation["self_test"], "passed");
    assert_eq!(verdict.isolation["network"], "enforced");
    assert_eq!(verdict.commands.len(), 1);
    let record = &verdict.commands[0];
    assert_eq!(record["exit_code"], 2);
    assert_eq!(record["network_denied"], line.as_str());
    assert_eq!(record["sweep"]["left_running"], 0);
    let check = verdict.checks.last().expect("a check");
    assert_eq!(
        check,
        &serde_json::json!({"check": "commands", "result": "NOT_RUN", "detail": [says]})
    );
    assert_eq!(
        listener.accept().map(|_| ()).map_err(|error| error.kind()),
        Err(ErrorKind::WouldBlock),
        "no connection left the sandbox"
    );

    // The wrong code fails an assertion as well, and that is something the candidate can fix.
    let verdict = project.verdict(&protected, &[pest], &add("return $a * $b;"));
    assert_eq!(
        (verdict.outcome, verdict.blockers),
        (
            Outcome::Fail,
            vec![
                "command_failed: vendor/bin/pest tests (exit 2); failing tests: Tests\\Feature\\StoreTest: it stores a sum (error), Tests\\Unit\\CalcTest: Adds (failure), Tests\\Unit\\CalcTest: Doubles with data set #0 (failure)"
                    .to_owned()
            ]
        )
    );
    assert_eq!(verdict.commands[0].get("network_denied"), None);

    // Outside the sandbox the same test file reaches the port.
    let mut child = Command::new(project.repo().join("vendor/bin/pest"))
        .args(["--colors=never", STORE])
        .current_dir(project.repo())
        .env_clear()
        .env("PATH", std::env::var_os("PATH").expect("a PATH"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start Pest");
    let arrived = reached(&listener, &mut child);
    let output = child.wait_with_output().expect("the output of Pest");
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(arrived, "a connection arrived: {printed}");
    assert!(!printed.contains("Operation not permitted"), "{printed}");
}
