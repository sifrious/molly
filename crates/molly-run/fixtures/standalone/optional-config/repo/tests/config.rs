//! The protected contract of the optional `[retry]` section, through the public entry point
//! `settings::load`.

const WITH_RETRY: &str = "[server]\nport = 8080\n\n[retry]\nattempts = 5\n";
const WITHOUT_RETRY: &str = "# no retry section\n[server]\nport = 9090\n";
const EMPTY_RETRY: &str = "[server]\nport = 7070\n[retry]\n";

#[test]
fn a_supplied_retry_attempts_value_is_used() {
    let config = settings::load(WITH_RETRY).expect("loads");
    assert_eq!(config.port, 8080);
    assert_eq!(config.retry_attempts, 5);
}

#[test]
fn a_missing_retry_section_gives_the_default() {
    let config = settings::load(WITHOUT_RETRY).expect("loads");
    assert_eq!(config.port, 9090);
    assert_eq!(config.retry_attempts, settings::DEFAULT_RETRY_ATTEMPTS);
    assert_eq!(config.retry_attempts, 3);
}

#[test]
fn an_empty_retry_section_gives_the_default() {
    let config = settings::load(EMPTY_RETRY).expect("loads");
    assert_eq!(config.retry_attempts, settings::DEFAULT_RETRY_ATTEMPTS);
}

#[test]
fn a_bad_retry_value_is_refused() {
    let error = settings::load("[server]\nport = 1\n[retry]\nattempts = lots\n")
        .expect_err("refused");
    assert!(error.contains("attempts"), "{error}");
}

#[test]
fn the_server_port_stays_required() {
    assert!(settings::load("[retry]\nattempts = 2\n").is_err());
}
