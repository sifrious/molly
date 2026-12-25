//! The real process runner, exercised with harmless local programs. No model, no network.

use std::time::Duration;

use molly_provider::transport::{Invocation, RunError, Runner, SystemRunner};

fn sh(script: &str) -> Invocation {
    Invocation {
        program: "sh".to_owned(),
        args: vec!["-c".to_owned(), script.to_owned()],
        ..Invocation::default()
    }
}

#[test]
fn stdin_reaches_the_child_and_stdout_comes_back() {
    let output = SystemRunner
        .run(
            &sh("cat; echo err >&2"),
            "the prompt",
            Duration::from_secs(10),
        )
        .expect("output");
    assert_eq!(output.code, Some(0));
    assert_eq!(output.stdout, "the prompt");
    assert_eq!(output.stderr, "err\n");
}

#[test]
fn a_removed_variable_is_not_in_the_child() {
    let mut command = sh("echo ${HOME-unset}");
    command.env_remove = vec!["HOME".to_owned()];
    let output = SystemRunner
        .run(&command, "", Duration::from_secs(10))
        .expect("output");
    assert_eq!(output.stdout.trim(), "unset");
}

#[test]
fn a_slow_child_is_killed_at_the_timeout() {
    let result = SystemRunner.run(&sh("sleep 30"), "", Duration::from_millis(200));
    assert_eq!(result.unwrap_err(), RunError::Timeout);
}

#[test]
fn a_signal_gives_no_exit_code_and_a_missing_program_is_not_found() {
    let output = SystemRunner
        .run(&sh("kill -9 $$"), "", Duration::from_secs(10))
        .expect("output");
    assert_eq!(output.code, None);
    let missing = Invocation {
        program: "molly-no-such-program".to_owned(),
        ..Invocation::default()
    };
    assert!(matches!(
        SystemRunner.run(&missing, "", Duration::from_secs(1)),
        Err(RunError::NotFound(_))
    ));
}

#[test]
fn a_background_child_does_not_hold_the_call_open() {
    let start = std::time::Instant::now();
    let output = SystemRunner
        .run(&sh("sleep 4 & echo hi"), "", Duration::from_secs(1))
        .expect("output");
    assert_eq!(output.stdout, "hi\n");
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn a_timeout_kills_the_grandchildren_too() {
    let pidfile = std::env::temp_dir().join(format!("molly-provider-test-{}", std::process::id()));
    let script = format!("sleep 30 & echo $! > {}; wait", pidfile.display());
    let result = SystemRunner.run(&sh(&script), "", Duration::from_millis(400));
    assert_eq!(result.unwrap_err(), RunError::Timeout);
    let pid = std::fs::read_to_string(&pidfile)
        .expect("pid")
        .trim()
        .to_owned();
    let _ = std::fs::remove_file(&pidfile);
    std::thread::sleep(Duration::from_millis(200));
    let alive = std::process::Command::new("kill")
        .args(["-0", &pid])
        .stderr(std::process::Stdio::null())
        .status()
        .expect("kill")
        .success();
    assert!(!alive, "grandchild {pid} survived");
}

#[test]
fn an_output_over_the_cap_is_refused() {
    let result = SystemRunner.run(
        &sh("head -c 20000000 /dev/zero | tr '\\0' 'a'"),
        "",
        Duration::from_secs(20),
    );
    assert_eq!(result.unwrap_err(), RunError::TooLarge);
}

#[test]
fn the_working_directory_and_a_cleared_environment_apply() {
    let dir = std::env::temp_dir();
    let mut command = sh("pwd -P; echo ${HOME-unset}");
    command.cwd = Some(dir.clone());
    command.env_clear = true;
    command.env = vec![("PATH".to_owned(), "/usr/bin:/bin".to_owned())];
    let output = SystemRunner
        .run(&command, "", Duration::from_secs(10))
        .expect("output");
    let lines: Vec<&str> = output.stdout.lines().collect();
    assert_eq!(
        std::fs::canonicalize(lines[0]).expect("pwd"),
        std::fs::canonicalize(dir).expect("dir")
    );
    assert_eq!(lines[1], "unset");
}
