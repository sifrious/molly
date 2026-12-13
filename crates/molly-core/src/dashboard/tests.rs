use super::*;

#[test]
fn only_loopback_addresses_and_hosts_are_accepted() {
    assert!(loopback("127.0.0.1").is_some());
    assert!(loopback("::1").is_some());
    assert!(loopback("0.0.0.0").is_none());
    assert!(loopback("192.168.1.2").is_none());
    assert!(host_is_loopback("127.0.0.1:8765"));
    assert!(host_is_loopback("localhost:8765"));
    assert!(host_is_loopback("[::1]:8765"));
    assert!(!host_is_loopback("evil.example:8765"));
    assert!(!host_is_loopback(""));
}

#[test]
fn html_is_escaped() {
    assert_eq!(escape("<script>\"&'"), "&lt;script&gt;&quot;&amp;&#39;");
}

#[test]
fn unknown_local_paths_are_scrubbed() {
    let scrub = Scrubber::new(&Sources {
        state: PathBuf::from("/nonexistent-state"),
        evidence: PathBuf::from("/nonexistent-evidence"),
    });
    let text = scrub.text("at /Users/someone/x/y.rs and /var/folders/ab/cd/T/z (fine)");
    assert!(!text.contains("/Users/"), "{text}");
    assert!(!text.contains("/var/folders/"), "{text}");
    assert!(
        scrub
            .text("/nonexistent-state/run-1")
            .starts_with("<state>")
    );
}
