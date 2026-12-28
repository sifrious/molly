use serde_json::json;

use super::*;

/// A verdict of the sandbox claims each control only after the self-test.
#[test]
fn only_a_sandbox_that_passed_its_self_test_says_enforced() {
    let contained = Isolation::Contained(None, ResourceLimits::default()).to_json();
    assert_eq!(contained["mode"], HERE.mode);
    assert_eq!(contained["self_test"], "passed");
    for control in ["filesystem_read", "filesystem_write", "network"] {
        assert_eq!(contained[control], "enforced", "{control}");
    }
    assert_eq!(contained["descendants"], HERE.descendants);
    assert_eq!(contained["limits"]["enforced"]["processes"]["maximum"], 256);
    assert_eq!(
        contained["limits"]["enforced"]["memory_mb"]["maximum"],
        8192
    );
    assert_eq!(
        contained["limits"]["enforced"]["cpu_seconds_per_process"]["maximum"],
        600
    );
    assert_eq!(
        contained["limits"]["enforced"]["file_mb_per_process"]["maximum"],
        1024
    );

    for isolation in [
        Isolation::Waiting,
        Isolation::Limited(OPTED_OUT),
        Isolation::Unavailable("no".to_owned()),
    ] {
        let value = isolation.to_json();
        assert_ne!(value["self_test"], "passed", "{value}");
        for control in [
            "filesystem_read",
            "filesystem_write",
            "network",
            "descendants",
        ] {
            assert_ne!(value[control], "enforced", "{value}");
            assert_ne!(value[control], "sandbox-membership-sweep", "{value}");
        }
        assert!(value["reason"].is_string(), "{value}");
    }
}

/// The opt-out keeps the old words, and never the words of the sandbox.
#[test]
fn a_verdict_without_the_sandbox_says_limited() {
    let limited = Isolation::Limited(OPTED_OUT);
    assert_eq!(limited.to_json()["mode"], "limited");
    assert_eq!(
        limited.to_json()["reason"],
        "MOLLY_VERIFY_ALLOW_UNISOLATED=1"
    );
    assert_eq!(limited.to_json()["descendants"], "process-group-only");
    assert_eq!(limited.uncertainty()[1], ISOLATION);
    for isolation in [
        Isolation::Waiting,
        Isolation::Limited("a unit test"),
        Isolation::Unavailable("no".to_owned()),
    ] {
        assert!(
            !isolation.uncertainty().contains(&ISOLATION_CONTAINED),
            "{isolation:?}"
        );
    }
    assert_eq!(
        Isolation::Contained(None, ResourceLimits::default()).uncertainty()[1],
        ISOLATION_CONTAINED
    );
}

#[test]
fn every_isolation_names_its_limits() {
    for isolation in [
        Isolation::Waiting,
        Isolation::Contained(None, ResourceLimits::default()),
        Isolation::Limited("a unit test"),
        Isolation::Unavailable("no".to_owned()),
    ] {
        let limits = isolation.to_json()["limits"].clone();
        assert!(
            limits["open"]
                .as_array()
                .is_some_and(|limits| !limits.is_empty()),
            "{isolation:?}"
        );
    }
}

#[test]
fn the_record_of_a_sweep_names_what_it_killed() {
    let swept = Swept {
        outside_group: 2,
        in_group: 1,
        left: 0,
        error: None,
    };
    assert_eq!(
        swept.to_json(),
        json!({"killed_outside_group": 2, "killed_in_group": 1, "left_running": 0})
    );
    let failed = Swept {
        error: Some("the processes cannot be listed".to_owned()),
        ..Swept::default()
    };
    assert_eq!(failed.to_json()["error"], "the processes cannot be listed");
}

/// A verdict names a program that is not `/usr/bin/sandbox-exec`, because the self-test cannot
/// tell one that puts only its probe in the sandbox.
#[test]
fn another_program_than_sandbox_exec_is_named() {
    let other = Isolation::Contained(
        Some("/somewhere/sandbox-exec".to_owned()),
        ResourceLimits::default(),
    )
    .to_json();
    assert_eq!(other["sandbox_exec"], "/somewhere/sandbox-exec");
    assert_eq!(
        other["limits"]["open"].as_array().map(Vec::len),
        Some(HERE.open.len() + 1)
    );
    assert_eq!(
        other["limits"]["open"]
            .as_array()
            .and_then(|limits| limits.last()),
        Some(&json!(HERE.other_program))
    );
    assert!(
        Isolation::Contained(None, ResourceLimits::default())
            .to_json()
            .get("sandbox_exec")
            .is_none()
    );
}

/// Commands without a sandbox start as they are written, and nothing sweeps after them.
#[test]
fn without_a_sandbox_a_command_is_the_program_itself() {
    let contain = Containment::none();
    assert_eq!(contain.command("cargo").get_program(), "cargo");
    assert!(contain.environment().is_none());
    assert!(contain.sweep(1).is_none());
    assert_eq!(contain.isolation(), Isolation::Limited("a unit test"));
}

/// The words of each system, read on every system. Only a sandbox that passed its self-test says
/// `enforced`, and a system without a sandbox never does.
#[test]
fn each_system_names_its_own_sandbox() {
    let contained = Isolation::Contained(None, ResourceLimits::default());
    for (sandbox, mode, descendants) in [
        (&SEATBELT, "macos-seatbelt", "sandbox-membership-sweep"),
        (&BUBBLEWRAP, "linux-bubblewrap", "pid-namespace"),
    ] {
        let value = contained.to_json_with(sandbox);
        assert_eq!(value["mode"], mode);
        assert_eq!(value["descendants"], descendants);
        assert_eq!(value["self_test"], "passed");
        assert_eq!(
            value["limits"]["enforced"]["processes"]["method"],
            sandbox.process_method
        );
        assert_eq!(value["limits"]["open"], json!(sandbox.open));
        assert!(sandbox.contained.contains(mode));

        let failed = Isolation::Unavailable("no".to_owned()).to_json_with(sandbox);
        assert_eq!(failed["mode"], mode);
        assert_eq!(failed["self_test"], "failed");
        assert_eq!(failed["network"], "not_enforced");
        assert_eq!(failed["limits"]["enforced"], json!({}));
    }
    let nowhere = Isolation::Unavailable(NO_SANDBOX.to_owned()).to_json_with(&UNSUPPORTED);
    assert_eq!(nowhere["mode"], "unsupported");
    assert_eq!(nowhere["filesystem_write"], "not_enforced");
}

/// Before a command has run, no system plans to run one without a sandbox.
#[test]
fn no_system_plans_to_run_without_a_sandbox() {
    if !opted_out() {
        assert_eq!(Isolation::planned(), Isolation::Waiting);
    }
}
