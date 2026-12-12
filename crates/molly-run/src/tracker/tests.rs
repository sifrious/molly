
use super::*;

#[test]
fn comment_ids_are_stable_uuid_shaped_and_differ_by_subject() {
    let a = comment_id("run-a", "started");
    assert_eq!(a, comment_id("run-a", "started"));
    assert_ne!(a, comment_id("run-a", "other"));
    assert_ne!(a, comment_id("run-b", "started"));
    let parts: Vec<&str> = a.split('-').collect();
    assert_eq!(
        parts.iter().map(|part| part.len()).collect::<Vec<_>>(),
        vec![8, 4, 4, 4, 12]
    );
    assert!(parts[2].starts_with('4'));
    assert!(matches!(parts[3].as_bytes()[0], b'8' | b'9' | b'a' | b'b'));
}

#[test]
fn only_https_or_loopback_http_urls_are_allowed() {
    assert!(tracker_url_error("https://api.linear.app/graphql").is_none());
    assert!(tracker_url_error("http://127.0.0.1:9/graphql").is_none());
    assert!(tracker_url_error("http://localhost:9/graphql").is_none());
    assert!(tracker_url_error("http://[::1]:9/graphql").is_none());
    assert!(tracker_url_error("http://127.0.0.2/graphql").is_none());
    assert!(tracker_url_error("http://api.linear.app/graphql").is_some());
    assert!(tracker_url_error("http://evil.example/graphql").is_some());
    assert!(tracker_url_error("file:///etc/passwd").is_some());
    // userinfo: the host is the LAN address, not localhost
    assert!(tracker_url_error("http://localhost:1@10.0.0.45:9/graphql").is_some());
    assert!(tracker_url_error("http://127.0.0.1:1@10.0.0.45:9/graphql").is_some());
    assert!(tracker_url_error("https://user:lin_api_SECRET@api.linear.app/graphql").is_some());
    // suffix / sibling names
    assert!(tracker_url_error("http://localhost./graphql").is_some());
    assert!(tracker_url_error("http://localhost.evil.com/graphql").is_some());
    assert!(tracker_url_error("http://127.0.0.1.evil.com/graphql").is_some());
    // percent-encoded hosts
    assert!(tracker_url_error("http://localhost%2eevil.com/graphql").is_some());
    assert!(tracker_url_error("http://127.0.0.1%2eevil.com/graphql").is_some());
    assert!(tracker_url_error("http://%6cocalhost/graphql").is_some());
    assert!(tracker_url_error("http://::1/graphql").is_some());
    assert_eq!(
        tracker_url_error("https://user:pass@api.linear.app/graphql").as_deref(),
        Some("userinfo not allowed")
    );
    assert_eq!(
        tracker_url_error("http://evil.example/graphql").as_deref(),
        Some("tracker url must be https (or http on loopback)")
    );
}

#[test]
fn posted_payloads_use_the_public_substitutes_from_the_scrub_map() {
    let names =
        parse_codename_map(r#"{"z-codename-fixture":"public-run","ZPrivateName":"public-name"}"#)
            .expect("map");
    let body = "Molly run `z-codename-fixture` started. Mentions ZPrivateName.";
    let scrubbed = apply_names(&names, body);
    assert_eq!(
        scrubbed,
        "Molly run `public-run` started. Mentions public-name."
    );
    assert!(!scrubbed.contains("z-codename-fixture"));
    assert!(!scrubbed.contains("ZPrivateName"));
    assert!(parse_codename_map("[]").is_err());
    assert!(parse_codename_map(r#"{"":"x"}"#).is_err());
}

#[test]
fn case_variant_names_are_scrubbed_in_every_posted_field() {
    // Fixture names only. Keys match ASCII-case-insensitively; values stay as written.
    let names = parse_codename_map(
            r#"{"zq-run":"pub-run","ZqBeta":"public-beta","zqtest":"pubtest","zq-codename-alpha":"public-alpha"}"#,
        )
        .expect("map");
    let entries = vec![
        json!({"phase": "intent", "epoch": 1, "command": "ZQTEST_Command", "key": "k1"}),
        json!({"phase": "result", "command": "verify", "key": "k2", "inputs": {"attempt": 1}, "result": {"diff_sha256": "aa", "verdict": {"outcome": "PASS", "checks": [{"check": "commands", "detail": {"protected_tests_confirmed": ["zqtest_exact", "ZQTEST_upper", "azqtestb_embedded", "ZqBeta_exact", "zqbeta_lower", "ZQBETA_upper"]}}]}}}),
        json!({"phase": "result", "command": "conclude", "key": "k3", "result": {"verdict": "PASS", "attempts": 1, "failed_attempts": 0, "prompt_tokens": 1, "completion_tokens": 1}}),
    ];
    let found = updates("ZQ-run", &entries);
    assert_eq!(found.len(), 3);
    let bodies: Vec<String> = found
        .iter()
        .map(|update| apply_names(&names, &update.body))
        .collect();
    // Every posted field (run id, first command, evidence path, protected tests, conclusion).
    let joined = bodies.join(
        "
",
    );
    for leaked in [
        "ZQ-run",
        "zq-run",
        "ZQTEST_Command",
        "zqtest_exact",
        "ZQTEST_upper",
        "azqtestb_embedded",
        "ZqBeta_exact",
        "zqbeta_lower",
        "ZQBETA_upper",
        "ZqBeta",
        "zqtest",
    ] {
        assert!(
            !joined.contains(leaked),
            "private name leaked ({leaked}): {joined}"
        );
    }
    assert!(bodies[0].contains("`pub-run`"), "{}", bodies[0]);
    assert!(bodies[0].contains("`pubtest_Command`"), "{}", bodies[0]);
    assert!(
        bodies[1].contains("<evidence>/pub-run/verify/"),
        "{}",
        bodies[1]
    );
    assert!(
            bodies[1].contains(
                "protected tests confirmed: pubtest_exact, pubtest_upper, apubtestb_embedded, public-beta_exact, public-beta_lower, public-beta_upper"
            ),
            "{}",
            bodies[1]
        );
    assert!(bodies[2].contains("`pub-run`"), "{}", bodies[2]);
    assert!(bodies[2].contains("<evidence>/pub-run/"), "{}", bodies[2]);
}

#[test]
fn tracker_failed_error_text_is_codename_scrubbed() {
    let names = parse_codename_map(r#"{"ZqBeta":"public-beta"}"#).expect("map");
    let scrubbed = apply_names(&names, "Linear refused ZqBeta and zqbeta_lower");
    assert_eq!(scrubbed, "Linear refused public-beta and public-beta_lower");
    assert!(!scrubbed.to_ascii_lowercase().contains("zqbeta"));
}

#[test]
#[cfg(unix)]
fn a_default_map_that_is_a_directory_or_dangling_symlink_is_an_error() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let home =
        std::env::temp_dir().join(format!("molly-scrub-home-{}-{nanos}", std::process::id()));
    let dir = home.join(".config/molly");
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("linear-scrub.json");

    std::fs::create_dir(&path).expect("map dir");
    let error = load_codename_map_at(None, Some(home.clone())).expect_err("dir");
    assert!(error.contains("not a readable file"), "{error}");
    std::fs::remove_dir(&path).expect("rmdir");

    std::os::unix::fs::symlink(dir.join("missing-target.json"), &path).expect("symlink");
    let error = load_codename_map_at(None, Some(home.clone())).expect_err("dangling");
    assert!(error.contains("not a readable file"), "{error}");
    std::fs::remove_file(&path).expect("unlink");

    let loaded = load_codename_map_at(None, Some(home.clone())).expect("missing");
    assert!(loaded.missing && loaded.names.is_empty());

    std::fs::write(&path, "{}").expect("empty");
    let loaded = load_codename_map_at(None, Some(home)).expect("empty");
    assert!(loaded.missing && loaded.names.is_empty());
}

#[test]
fn updates_are_deduped_by_subject() {
    let entries = vec![
        json!({"phase": "intent", "epoch": 1, "command": "model_request", "key": "k1"}),
        json!({"phase": "result", "command": "verify", "key": "same", "inputs": {"attempt": 1}, "result": {"diff_sha256": "aa", "verdict": {"outcome": "FAIL", "checks": []}}}),
        json!({"phase": "result", "command": "verify", "key": "same", "inputs": {"attempt": 1}, "result": {"diff_sha256": "bb", "verdict": {"outcome": "PASS", "checks": []}}}),
    ];
    let found = updates("run-a", &entries);
    assert_eq!(
        found
            .iter()
            .map(|update| update.subject.as_str())
            .collect::<Vec<_>>(),
        vec!["started", "same"]
    );
    assert!(found[1].body.contains("**FAIL**"));
}

#[test]
fn debug_never_shows_the_token() {
    let config = TrackerConfig {
        url: "https://x".to_owned(),
        issue: "MME-1".to_owned(),
        token: "lin_api_SECRET".to_owned(),
        names: vec![(b"secret-codename".to_vec(), "public-name".to_owned())],
    };
    let shown = format!("{config:?}");
    assert!(!shown.contains("SECRET"));
    assert!(!shown.contains("secret-codename"));
}

#[test]
fn updates_come_from_journal_entries_in_order() {
    let entries = vec![
        json!({"phase": "intent", "epoch": 1, "command": "model_request", "key": "k1"}),
        json!({"phase": "result", "command": "verify", "key": "k2", "inputs": {"attempt": 1}, "result": {"diff_sha256": "dd", "verdict": {"outcome": "PASS", "checks": [{"check": "commands", "detail": {"protected_tests_confirmed": ["t_one"]}}]}}}),
        json!({"phase": "result", "command": "conclude", "key": "k3", "result": {"verdict": "FAIL", "attempts": 1, "failed_attempts": 1, "prompt_tokens": 3, "completion_tokens": 4}}),
    ];
    let found = updates("run-a", &entries);
    assert_eq!(
        found.iter().map(|update| update.kind).collect::<Vec<_>>(),
        vec!["started", "verdict", "concluded"]
    );
    assert!(found[1].body.contains("**PASS**") && found[1].body.contains("`dd`"));
    assert!(found[1].body.contains("t_one"));
    assert!(!found.iter().any(|update| update.body.contains("/Users/")));
}
