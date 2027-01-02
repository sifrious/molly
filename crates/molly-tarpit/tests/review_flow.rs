//! Baseline, delta and cache through a fake provider. No test calls a model or the network.

use std::sync::Mutex;
use std::time::Duration;

use molly_tarpit::provider::{
    Availability, Provider, ProviderError, ProviderKind, Reply, Request, Tier, Usage,
};
use molly_tarpit::{
    BaselineStatus, CachedReview, DirCache, Files, Framing, NoCache, ReviewCache, ReviewError,
    Reviewer, baseline, delta, prompt,
};
use serde_json::{Value, json};

/// Replies from a script, in order, and every request it was sent.
struct Fake {
    replies: Mutex<Vec<String>>,
    requests: Mutex<Vec<Request>>,
    availability: Availability,
}

impl Fake {
    fn new(replies: Vec<String>) -> Fake {
        Fake {
            replies: Mutex::new(replies.into_iter().rev().collect()),
            requests: Mutex::new(Vec::new()),
            availability: Availability::Ready,
        }
    }

    fn sent(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

impl Provider for Fake {
    fn kind(&self) -> ProviderKind {
        ProviderKind::ClaudeCode
    }

    fn availability(&self, _model: &str) -> Availability {
        self.availability.clone()
    }

    fn warm(&self, _model: &str, _keep_alive: Option<i64>) -> Result<(), ProviderError> {
        Ok(())
    }

    fn ask(&self, request: &Request) -> Result<Reply, ProviderError> {
        self.requests.lock().unwrap().push(request.clone());
        let text = self
            .replies
            .lock()
            .unwrap()
            .pop()
            .ok_or(ProviderError::Interrupted)?;
        Ok(Reply {
            text,
            model: "claude-sonnet-fake".into(),
            usage: Usage::default(),
            request_ms: 1,
            total_duration_ns: None,
            cost_usd: None,
            truncated: false,
        })
    }
}

fn reviewer<'a>(provider: &'a Fake, cache: &'a dyn ReviewCache) -> Reviewer<'a> {
    Reviewer {
        provider,
        tier: Tier::Sonnet,
        model: "sonnet".into(),
        framing: Framing::Chat,
        max_output_tokens: 4096,
        max_prompt_tokens: None,
        timeout: Duration::from_secs(60),
        cache,
    }
}

fn clean_checks() -> Value {
    let mut checks = serde_json::Map::new();
    for code in ["A", "B", "C", "D", "E", "F", "G"] {
        checks.insert(
            code.into(),
            json!({"status": "clean", "evidence": "Read every line."}),
        );
    }
    Value::Object(checks)
}

fn reply(findings: Vec<Value>) -> String {
    let mut checks = clean_checks();
    for finding in &findings {
        let code = finding["code"].as_str().unwrap().to_owned();
        checks[&code] = json!({"status": "findings", "evidence": "See the finding."});
    }
    json!({"checks": checks, "findings": findings}).to_string()
}

fn finding(code: &str, path: &str, line: i64, classification: &str) -> Value {
    json!({
        "code": code,
        "classification": classification,
        "severity": "warning",
        "path": path,
        "line": line,
        "problem": "It stores a value it could derive.",
        "recommendation": "Derive it.",
        "observations": [],
    })
}

const OLD: &str = "<?php\n\nclass Weight\n{\n    public int $total = 0;\n}\n";
const NEW: &str =
    "<?php\n\nclass Weight\n{\n    public int $total = 0;\n    public int $count = 0;\n}\n";

fn files(path: &str, text: Option<&str>) -> Files {
    vec![(path.to_owned(), text.map(|text| text.as_bytes().to_vec()))]
}

#[test]
fn the_request_is_the_php_chat_prompt() {
    let fake = Fake::new(vec![reply(vec![])]);
    let review = reviewer(&fake, &NoCache)
        .review(
            "Add a count.",
            &files("app/Weight.php", Some(OLD)),
            &files("app/Weight.php", Some(NEW)),
            None,
        )
        .unwrap();
    assert!(review.findings.is_empty());

    let requests = fake.requests.lock().unwrap();
    let request = &requests[0];
    assert_eq!(
        request.system.as_deref(),
        Some(prompt::chat_system().as_str())
    );
    assert!(request.prompt.starts_with(
        "{\"task\":\"Add a count.\",\"structure\":{\"version\":1,\"mode\":\"unmeasured\""
    ));
    assert!(
        request
            .prompt
            .contains("\"before\":{\"app\\/Weight.php\":\"<?php")
    );
    assert_eq!(request.tools, Vec::<String>::new());
    assert_eq!(request.prompt_sha256.len(), 64);
}

#[test]
fn an_invalid_reply_is_refused_and_not_cached() {
    let fake = Fake::new(vec!["I think it is fine.".into(), reply(vec![])]);
    let directory =
        std::env::temp_dir().join(format!("molly-tarpit-invalid-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let cache = DirCache::new(&directory);
    let reviewer = reviewer(&fake, &cache);
    let (before, after) = (
        files("app/Weight.php", Some(OLD)),
        files("app/Weight.php", Some(NEW)),
    );

    assert_eq!(
        reviewer.review("t", &before, &after, None).unwrap_err(),
        ReviewError::Invalid
    );
    assert!(!reviewer.review("t", &before, &after, None).unwrap().cached);
    assert!(reviewer.review("t", &before, &after, None).unwrap().cached);
    assert_eq!(fake.sent(), 2);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_finding_outside_the_file_is_refused() {
    let fake = Fake::new(vec![reply(vec![finding(
        "A",
        "app/Weight.php",
        99,
        "accidental",
    )])]);
    let result = reviewer(&fake, &NoCache).review(
        "t",
        &files("app/Weight.php", Some(OLD)),
        &files("app/Weight.php", Some(NEW)),
        None,
    );
    assert_eq!(result.unwrap_err(), ReviewError::Invalid);
}

#[test]
fn a_stale_packet_is_refused_before_the_model_is_asked() {
    let fake = Fake::new(vec![]);
    let reviewer = reviewer(&fake, &NoCache);
    let stale = molly_tarpit::observations::unmeasured(
        &files("app/Weight.php", Some(OLD)),
        &files("app/Weight.php", Some(OLD)),
        "x",
    );
    let error = reviewer
        .review(
            "t",
            &files("app/Weight.php", Some(OLD)),
            &files("app/Weight.php", Some(NEW)),
            Some(stale),
        )
        .unwrap_err();
    assert!(error.to_string().starts_with("REVIEW_EVIDENCE_STALE:"));
    assert_eq!(fake.sent(), 0);
}

#[test]
fn an_unavailable_provider_is_not_asked() {
    let mut fake = Fake::new(vec![reply(vec![])]);
    fake.availability = Availability::WindowExhausted { resets_at_ms: None };
    let error = reviewer(&fake, &NoCache)
        .review(
            "t",
            &files("a.php", Some(OLD)),
            &files("a.php", Some(OLD)),
            None,
        )
        .unwrap_err();
    assert!(matches!(error, ReviewError::Unavailable(_)));
    assert_eq!(fake.sent(), 0);
}

#[test]
fn baseline_then_delta_reports_only_what_the_change_added() {
    let path = "app/Weight.php";
    let fake = Fake::new(vec![
        // Baseline: line 5 already stores a derivable total.
        reply(vec![finding("A", path, 5, "accidental")]),
        // Delta: the same finding (now still line 5) and a new one on line 6.
        reply(vec![
            finding("A", path, 5, "accidental"),
            finding("A", path, 6, "accidental"),
        ]),
    ]);
    let reviewer = reviewer(&fake, &NoCache);

    let receipt = baseline(&reviewer, &[(path.to_owned(), OLD.as_bytes().to_vec())]);
    assert_eq!(receipt.status(), BaselineStatus::AccidentalFound);
    let route = receipt.route_input(Some(&"a".repeat(64)));
    assert_eq!(route["status"], "accidental_found");
    assert!(route["accidental"][0].get("observations").is_none());

    let result = delta(
        &reviewer,
        "Add a count.",
        &files(path, Some(OLD)),
        &files(path, Some(NEW)),
        &receipt,
        None,
    );
    assert_eq!(result.carried.len(), 1);
    assert_eq!(result.new_accidental().len(), 1);
    assert_eq!(result.new_accidental()[0].line, 6);
    assert_eq!(result.outcome(), "new_accidental_found");

    // Nothing in either document claims a pass.
    for document in [
        receipt.to_value().to_string(),
        result.to_value().to_string(),
    ] {
        for word in ["\"passed\"", "\"verified\"", "\"verdict\"", "\"approved\""] {
            assert!(!document.contains(word), "{word} in {document}");
        }
    }
}

#[test]
fn a_failed_baseline_is_missing_for_the_router() {
    let fake = Fake::new(vec!["not json".into()]);
    let receipt = baseline(
        &reviewer(&fake, &NoCache),
        &[("a.php".into(), OLD.as_bytes().to_vec())],
    );
    assert_eq!(receipt.status(), BaselineStatus::Incomplete);
    assert_eq!(
        receipt.route_input(Some(&"a".repeat(64))),
        json!({"status": "missing", "receipt_sha256": null, "accidental": []})
    );
}

#[test]
fn the_baseline_cache_is_keyed_by_file_bytes() {
    let directory = std::env::temp_dir().join(format!("molly-tarpit-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let cache = DirCache::new(&directory);
    let fake = Fake::new(vec![reply(vec![]), reply(vec![])]);
    let reviewer = reviewer(&fake, &cache);

    let first = baseline(&reviewer, &[("a.php".into(), OLD.as_bytes().to_vec())]);
    let again = baseline(&reviewer, &[("a.php".into(), OLD.as_bytes().to_vec())]);
    let changed = baseline(&reviewer, &[("a.php".into(), NEW.as_bytes().to_vec())]);
    assert_eq!(fake.sent(), 2);
    assert!(!first.files[0].review.as_ref().unwrap().cached);
    assert!(again.files[0].review.as_ref().unwrap().cached);
    assert!(!changed.files[0].review.as_ref().unwrap().cached);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let entry = std::fs::read_dir(&directory)
            .unwrap()
            .flatten()
            .next()
            .unwrap();
        assert_eq!(
            entry.metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert!(cache.get("../../etc/passwd").is_none());
    assert!(
        cache
            .put(
                "nope",
                &CachedReview {
                    model: "m".into(),
                    review: json!({})
                }
            )
            .is_err()
    );
    let _ = std::fs::remove_dir_all(&directory);
}

fn reviewer_with(provider: &Fake, framing: Framing) -> Reviewer<'_> {
    Reviewer {
        framing,
        ..reviewer(provider, &NoCache)
    }
}

/// One reply through the whole reviewer, against `OLD` → `NEW` in `app/Weight.php` (8 lines).
fn outcome(text: String, framing: Framing) -> Result<molly_tarpit::Review, ReviewError> {
    let fake = Fake::new(vec![text]);
    reviewer_with(&fake, framing).review(
        "t",
        &files("app/Weight.php", Some(OLD)),
        &files("app/Weight.php", Some(NEW)),
        None,
    )
}

fn with_finding(edit: impl Fn(&mut Value)) -> String {
    let mut value = finding("A", "app/Weight.php", 6, "accidental");
    edit(&mut value);
    reply(vec![value])
}

#[test]
fn the_reviewer_refuses_every_incomplete_or_inconsistent_reply() {
    let mut checks = clean_checks();
    checks["A"]["evidence"] = json!("   ");
    let empty_evidence = json!({"checks": checks, "findings": []}).to_string();
    let mut checks = clean_checks();
    checks["B"]["status"] = json!("findings");
    let findings_without_finding = json!({"checks": checks, "findings": []}).to_string();
    let valid = reply(vec![]);

    let probes: Vec<(&str, String)> = vec![
        (
            "observations is an empty string",
            with_finding(|f| f["observations"] = json!("")),
        ),
        ("line 0", with_finding(|f| f["line"] = json!(0))),
        ("line past the end", with_finding(|f| f["line"] = json!(10))),
        ("line as a string", with_finding(|f| f["line"] = json!("5"))),
        ("line as 5.0", with_finding(|f| f["line"] = json!(5.0))),
        (
            "unknown path",
            with_finding(|f| f["path"] = json!("app/Other.php")),
        ),
        ("empty reply", String::new()),
        ("truncated JSON", valid[..valid.len() - 10].to_owned()),
        ("empty evidence", empty_evidence),
        ("findings status with no finding", findings_without_finding),
        ("extra key", with_finding(|f| f["note"] = json!("x"))),
        (
            "blocking essential",
            with_finding(|f| {
                f["severity"] = json!("blocking");
                f["classification"] = json!("essential");
            }),
        ),
        (
            "unknown observation id",
            with_finding(|f| f["observations"] = json!(["f-0123456789abcdef"])),
        ),
    ];
    for (name, text) in probes {
        assert_eq!(
            outcome(text, Framing::Chat).unwrap_err(),
            ReviewError::Invalid,
            "{name}"
        );
    }

    // The single-prompt framing takes one JSON object, never a fenced one.
    let fenced = format!("```json\n{valid}\n```");
    assert!(outcome(fenced.clone(), Framing::Chat).is_ok());
    assert_eq!(
        outcome(fenced, Framing::Single).unwrap_err(),
        ReviewError::Invalid
    );
    assert!(outcome(valid, Framing::Single).is_ok());
}

#[test]
fn non_utf8_files_are_refused_before_the_model_is_asked() {
    let fake = Fake::new(vec![reply(vec![])]);
    let error = reviewer(&fake, &NoCache)
        .review(
            "t",
            &vec![("a.php".into(), Some(vec![0xff, 0xfe]))],
            &vec![("a.php".into(), Some(vec![0xff, 0xfe]))],
            None,
        )
        .unwrap_err();
    assert!(matches!(error, ReviewError::Input(_)));
    assert_eq!(fake.sent(), 0);
}

/// A provider that marks every reply as cut off at the token limit.
struct Truncating(Fake);

impl Provider for Truncating {
    fn kind(&self) -> ProviderKind {
        self.0.kind()
    }
    fn availability(&self, model: &str) -> Availability {
        self.0.availability(model)
    }
    fn warm(&self, model: &str, keep_alive: Option<i64>) -> Result<(), ProviderError> {
        self.0.warm(model, keep_alive)
    }
    fn ask(&self, request: &Request) -> Result<Reply, ProviderError> {
        let mut reply = self.0.ask(request)?;
        reply.truncated = true;
        Ok(reply)
    }
}

#[test]
fn a_truncated_reply_is_invalid_even_when_it_decodes() {
    let provider = Truncating(Fake::new(vec![reply(vec![])]));
    let reviewer = Reviewer {
        provider: &provider,
        ..reviewer(&provider.0, &NoCache)
    };
    let error = reviewer
        .review(
            "t",
            &files("a.php", Some(OLD)),
            &files("a.php", Some(OLD)),
            None,
        )
        .unwrap_err();
    assert_eq!(error, ReviewError::Invalid);
}

#[test]
fn a_tampered_cache_entry_is_validated_and_ignored() {
    let directory =
        std::env::temp_dir().join(format!("molly-tarpit-tamper-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let cache = DirCache::new(&directory);
    let fake = Fake::new(vec![
        reply(vec![finding("A", "a.php", 2, "accidental")]),
        reply(vec![finding("A", "a.php", 2, "accidental")]),
    ]);
    let reviewer = reviewer(&fake, &cache);
    let first = baseline(&reviewer, &[("a.php".into(), OLD.as_bytes().to_vec())]);
    assert_eq!(first.status(), BaselineStatus::AccidentalFound);

    // Overwrite the entry with a review that has no checks at all.
    let entry = std::fs::read_dir(&directory)
        .unwrap()
        .flatten()
        .next()
        .unwrap()
        .path();
    let mut document: Value = serde_json::from_slice(&std::fs::read(&entry).unwrap()).unwrap();
    document["review"] = json!({"checks": "anything", "findings": []});
    std::fs::write(&entry, document.to_string()).unwrap();

    let again = baseline(&reviewer, &[("a.php".into(), OLD.as_bytes().to_vec())]);
    assert_eq!(again.status(), BaselineStatus::AccidentalFound);
    assert!(!again.files[0].review.as_ref().unwrap().cached);
    assert_eq!(fake.sent(), 2);

    #[cfg(unix)]
    {
        // A symlinked entry is not read.
        let key = entry.file_stem().unwrap().to_string_lossy().into_owned();
        let elsewhere = directory.with_extension("elsewhere.json");
        std::fs::copy(&entry, &elsewhere).unwrap();
        std::fs::remove_file(&entry).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &entry).unwrap();
        assert!(cache.get(&key).is_none());
        let _ = std::fs::remove_file(&elsewhere);

        // A group-writable cache directory is tightened before the next write.
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o777)).unwrap();
        cache
            .put(
                &"c".repeat(64),
                &CachedReview {
                    model: "m".into(),
                    review: json!({}),
                },
            )
            .unwrap();
        let mode = std::fs::metadata(&directory).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_cache_key_names_the_provider() {
    let fake = Fake::new(vec![]);
    let request = prompt::build(Framing::Chat, "{}");
    let claude = reviewer(&fake, &NoCache).cache_key(&request);

    struct Other(Fake);
    impl Provider for Other {
        fn kind(&self) -> ProviderKind {
            ProviderKind::Ollama
        }
        fn availability(&self, model: &str) -> Availability {
            self.0.availability(model)
        }
        fn warm(&self, model: &str, keep_alive: Option<i64>) -> Result<(), ProviderError> {
            self.0.warm(model, keep_alive)
        }
        fn ask(&self, request: &Request) -> Result<Reply, ProviderError> {
            self.0.ask(request)
        }
    }
    let other = Other(Fake::new(vec![]));
    let ollama = Reviewer {
        provider: &other,
        ..reviewer(&fake, &NoCache)
    }
    .cache_key(&request);
    assert_ne!(claude, ollama);
}

#[test]
fn a_clean_route_input_always_quotes_a_receipt() {
    let fake = Fake::new(vec![reply(vec![]), reply(vec![])]);
    let receipt = baseline(
        &reviewer(&fake, &NoCache),
        &[("a.php".into(), OLD.as_bytes().to_vec())],
    );
    assert_eq!(receipt.status(), BaselineStatus::Clean);
    let missing = json!({"status": "missing", "receipt_sha256": null, "accidental": []});
    assert_eq!(receipt.route_input(None), missing);
    assert_eq!(receipt.route_input(Some("not-a-sha")), missing);

    let directory = std::env::temp_dir().join(format!("molly-tarpit-route-{}", std::process::id()));
    let input = receipt
        .write_route_input(&directory.join("tarpit-baseline.json"))
        .unwrap();
    assert_eq!(input["status"], "clean");
    assert_eq!(input["receipt_sha256"].as_str().unwrap().len(), 64);
    let _ = std::fs::remove_dir_all(&directory);
}

mod carry {
    use super::*;

    const BEFORE: &str = "<?php\n\nclass Weight\n{\n    public function a(): int\n    {\n        return 1;\n    }\n}\n";

    /// Baseline `BEFORE` with `baseline_findings`, then a delta to `after` with `delta_findings`.
    fn run(
        after: &str,
        baseline_findings: Vec<Value>,
        delta_findings: Vec<Value>,
    ) -> molly_tarpit::DeltaReceipt {
        run_from(BEFORE, after, baseline_findings, delta_findings)
    }

    fn run_from(
        before: &str,
        after: &str,
        baseline_findings: Vec<Value>,
        delta_findings: Vec<Value>,
    ) -> molly_tarpit::DeltaReceipt {
        let fake = Fake::new(vec![reply(baseline_findings), reply(delta_findings)]);
        let reviewer = reviewer(&fake, &NoCache);
        let path = "app/Weight.php";
        let receipt = baseline(&reviewer, &[(path.to_owned(), before.as_bytes().to_vec())]);
        delta(
            &reviewer,
            "t",
            &files(path, Some(before)),
            &files(path, Some(after)),
            &receipt,
            None,
        )
    }

    fn at(line: i64, severity: &str) -> Value {
        let mut value = finding("E", "app/Weight.php", line, "accidental");
        value["severity"] = json!(severity);
        value
    }

    #[test]
    fn the_same_text_on_a_new_line_is_new() {
        let after = "<?php\n\nclass Weight\n{\n    public function a(): int\n    {\n        return 1;\n    }\n\n    public function b(): int\n    {\n        return 1;\n    }\n}\n";
        let result = run(after, vec![at(7, "warning")], vec![at(12, "blocking")]);
        assert_eq!((result.new.len(), result.carried.len()), (1, 0));
        assert_eq!(result.outcome(), "new_accidental_found");
    }

    #[test]
    fn a_raised_severity_is_new() {
        let result = run(BEFORE, vec![at(7, "warning")], vec![at(7, "blocking")]);
        assert_eq!((result.new.len(), result.carried.len()), (1, 0));
    }

    #[test]
    fn an_untouched_line_is_carried() {
        let result = run(BEFORE, vec![at(7, "blocking")], vec![at(7, "warning")]);
        assert_eq!((result.new.len(), result.carried.len()), (0, 1));
        assert_eq!(result.outcome(), "no_new_accidental");
    }

    #[test]
    fn an_untouched_line_shifted_by_an_insertion_above_is_carried() {
        let after = "<?php\n\nclass Weight\n{\n    public int $count = 0;\n\n    public function a(): int\n    {\n        return 1;\n    }\n}\n";
        let result = run(after, vec![at(7, "warning")], vec![at(9, "warning")]);
        assert_eq!((result.new.len(), result.carried.len()), (0, 1));
    }

    #[test]
    fn an_edited_line_is_new() {
        let after = BEFORE.replace("return 1;", "return 2;");
        let result = run(&after, vec![at(7, "warning")], vec![at(7, "warning")]);
        assert_eq!((result.new.len(), result.carried.len()), (1, 0));
    }

    #[test]
    fn a_moved_block_is_new() {
        // Lines 2 to 4 (a block) move below six other lines; the diff keeps the six in place.
        let block = "function a(): int {\n    return 1;\n}\n";
        let rest = "$b = 2;\n$c = 3;\n$d = 4;\n$e = 5;\n$f = 6;\n$g = 7;\n";
        let before = format!("<?php\n{block}{rest}");
        let after = format!("<?php\n{rest}{block}");
        let control = run_from(
            &before,
            &before,
            vec![at(3, "warning")],
            vec![at(3, "warning")],
        );
        assert_eq!(control.carried.len(), 1);
        let result = run_from(
            &before,
            &after,
            vec![at(3, "warning")],
            vec![at(9, "warning")],
        );
        assert_eq!((result.new.len(), result.carried.len()), (1, 0));
    }
}

#[test]
fn a_review_is_handed_over_as_a_versioned_document() {
    let path = "app/Weight.php";
    for (findings, severity) in [
        (vec![], "none"),
        (vec![finding("A", path, 5, "accidental")], "warning"),
    ] {
        let review = outcome(reply(findings), Framing::Chat).expect("a valid review");
        let handoff = review.to_handoff(&[path.to_owned()]).expect("a document");
        let handoff = json!(handoff);
        assert_eq!(handoff["schema_version"], 1);
        assert_eq!(handoff["record"]["severity"], severity);
        assert_eq!(handoff["record"]["files"], json!([path]));
        for (field, value) in review.to_value().as_object().expect("an object") {
            assert_eq!(&handoff["record"][field], value, "{field}");
        }
    }
}
