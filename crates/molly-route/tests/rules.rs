//! The routing ladder and the config-driven thresholds, each on a small hand-off.

use molly_route::{Attempts, Baseline, Request, route, sha256_hex};
use serde_json::{Value, json};
use std::path::Path;

fn fixture(relative: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contracts/wave0")
        .join(relative);
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn handoff(files: &[&str]) -> Value {
    let mut doc = fixture("fixtures/handoff/minimal.json");
    doc["task"]["authorized_files"] = json!(files);
    doc["mapping"]["native_files"] = json!(files);
    doc
}

fn clean() -> Baseline {
    serde_json::from_value(
        json!({"status": "clean", "receipt_sha256": sha256_hex(b"r"), "accidental": []}),
    )
    .unwrap()
}

fn finding() -> Value {
    json!({"code": "F", "classification": "accidental", "severity": "blocking",
        "path": "a/1.php", "line": 3, "problem": "too long", "recommendation": "split it"})
}

/// An earlier attempt; `decide` numbers them 1, 2, ... in order.
fn previous(tier: &str, outcome: &str, digest: Option<&str>) -> Value {
    json!({"tier": tier, "outcome": outcome, "digest": digest})
}

fn history(previous: &[Value]) -> Value {
    let list: Vec<Value> = previous
        .iter()
        .enumerate()
        .map(|(i, p)| {
            json!({"attempt": i + 1, "run_id": format!("run-a{}", i + 1), "tier": p["tier"], "outcome": p["outcome"],
                "fingerprint": p["digest"].as_str().map(|d| json!({"digest": d.repeat(64)}))})
        })
        .collect();
    json!({"number": previous.len() + 1, "previous": list})
}

fn try_route(
    handoff: &Value,
    config: &Value,
    baseline: Baseline,
    attempts: Value,
) -> Result<Value, String> {
    let attempts: Attempts = serde_json::from_value(attempts).map_err(|e| e.to_string())?;
    route(&Request {
        handoff_bytes: &serde_json::to_vec(handoff).unwrap(),
        config_bytes: &serde_json::to_vec(config).unwrap(),
        baseline,
        attempts,
        routed_at: Some("2026-12-21T19:02:00Z".into()),
        current_files: None,
    })
}

fn decide(handoff: &Value, config: &Value, baseline: Baseline, previous: &[Value]) -> Value {
    try_route(handoff, config, baseline, history(previous)).unwrap()["decision"].clone()
}

fn config() -> Value {
    fixture("fixtures/routing-config/parity.json")
}

const ONE: &[&str] = &["app/Native/Copy.php"];
const TWO: &[&str] = &["a/1.php", "a/2.php"];

fn small() -> Value {
    let mut doc = handoff(ONE);
    doc["mapping"]["one_to_one"] = json!(true);
    doc
}

fn rule(d: &Value) -> (Option<&str>, Option<&str>) {
    (d["tier"].as_str(), d["rule"].as_str())
}

#[test]
fn one_small_file_goes_to_haiku() {
    let d = decide(&small(), &config(), clean(), &[]);
    assert_eq!(rule(&d), (Some("haiku"), Some("haiku.small")));
    assert_eq!(d["rules_matched"], json!(["haiku.small"]));
}

#[test]
fn haiku_boundaries_are_the_configured_ones() {
    let lines = |added: u64| {
        let mut doc = small();
        doc["change"]["web"]["lines_added"] = json!(added);
        doc["change"]["web"]["lines_removed"] = json!(0);
        doc
    };
    assert_eq!(decide(&lines(40), &config(), clean(), &[])["tier"], "haiku");
    assert_eq!(
        decide(&lines(41), &config(), clean(), &[])["tier"],
        "sonnet"
    );
    let mut cfg = config();
    cfg["haiku"]["max_web_diff_lines"] = json!(5);
    assert_eq!(
        decide(&small(), &cfg, clean(), &[])["rule"],
        "sonnet.default"
    );

    let mut not_one_to_one = small();
    not_one_to_one["mapping"]["one_to_one"] = json!(false);
    assert_eq!(
        decide(&not_one_to_one, &config(), clean(), &[])["tier"],
        "sonnet"
    );
    cfg = config();
    cfg["haiku"]["require_one_to_one"] = json!(false);
    assert_eq!(decide(&not_one_to_one, &cfg, clean(), &[])["tier"], "haiku");
}

#[test]
fn the_opus_file_threshold_comes_from_the_config() {
    let three = handoff(&["a/1.php", "a/2.php", "a/3.php"]);
    assert_eq!(decide(&three, &config(), clean(), &[])["tier"], "sonnet");
    let mut cfg = config();
    cfg["opus"]["min_authorized_files"] = json!(3);
    let d = decide(&three, &cfg, clean(), &[]);
    assert_eq!(rule(&d), (Some("opus"), Some("opus.files")));
}

#[test]
fn a_sensitive_glob_from_the_config_sends_opus() {
    let doc = handoff(&["app/Services/Payments/Charge.php", "a/2.php"]);
    let d = decide(&doc, &config(), clean(), &[]);
    assert_eq!(d["rule"], "opus.sensitive");
    let mut cfg = config();
    cfg["sensitive_paths"] = json!([]);
    assert_eq!(decide(&doc, &cfg, clean(), &[])["rule"], "sonnet.default");
}

#[test]
fn sensitive_globs_ignore_ascii_case() {
    for path in [
        "app/http/middleware/Auth.php",
        "Database/Migrations/2026_x.php",
        "config/Auth.php",
        "app/Livewire/Native/checkout.php",
    ] {
        let mut doc = handoff(&[path]);
        doc["mapping"]["one_to_one"] = json!(true);
        let d = decide(&doc, &config(), clean(), &[]);
        assert_eq!(rule(&d), (Some("opus"), Some("opus.sensitive")), "{path}");
    }
}

#[test]
fn a_hand_off_only_sensitive_area_sends_opus() {
    let mut doc = small();
    doc["sensitive"]["areas"] = json!(["payments"]);
    let produced = try_route(&doc, &config(), clean(), history(&[])).unwrap();
    assert_eq!(produced["inputs"]["sensitive_matches"], json!([]));
    assert_eq!(produced["decision"]["rule"], "opus.sensitive");
    assert_eq!(
        produced["decision"]["rules_matched"],
        json!(["opus.sensitive"])
    );
}

#[test]
fn diverged_and_a_person_mapping_each_decide_alone() {
    let mut doc = handoff(TWO);
    doc["change"]["verdict"] = json!("diverged");
    let d = decide(&doc, &config(), clean(), &[]);
    assert_eq!(
        (rule(&d), &d["rules_matched"]),
        (
            (Some("opus"), Some("opus.diverged")),
            &json!(["opus.diverged"])
        )
    );

    let mut doc = handoff(TWO);
    doc["mapping"]["confirmed_by"] = json!("person");
    doc["mapping"]["person"] = json!("Mary");
    let d = decide(&doc, &config(), clean(), &[]);
    assert_eq!(d["rules_matched"], json!(["opus.person_mapping"]));
    assert_eq!(d["tier"], "opus");
}

#[test]
fn a_haiku_fail_moves_to_sonnet_and_haiku_small_is_not_listed() {
    let d = decide(
        &small(),
        &config(),
        clean(),
        &[previous("haiku", "FAIL", Some("a"))],
    );
    assert_eq!(rule(&d), (Some("sonnet"), Some("escalate.haiku_to_sonnet")));
    assert_eq!(d["rules_matched"], json!(["escalate.haiku_to_sonnet"]));
}

#[test]
fn a_sonnet_fail_keeps_a_small_change_off_haiku() {
    let d = decide(
        &small(),
        &config(),
        clean(),
        &[previous("sonnet", "FAIL", Some("a"))],
    );
    assert_eq!(rule(&d), (Some("sonnet"), Some("sonnet.default")));
}

#[test]
fn sonnet_fails_escalate_alone_before_the_third_attempt() {
    let mut cfg = config();
    cfg["escalation"]["sonnet_fails_to_opus"] = json!(1);
    let d = decide(
        &handoff(TWO),
        &cfg,
        clean(),
        &[previous("sonnet", "FAIL", Some("a"))],
    );
    assert_eq!(d["rules_matched"], json!(["escalate.sonnet_to_opus"]));
    assert_eq!(d["tier"], "opus");
}

#[test]
fn two_sonnet_fails_move_to_opus_on_the_third_attempt() {
    let d = decide(
        &handoff(TWO),
        &config(),
        clean(),
        &[
            previous("sonnet", "FAIL", Some("a")),
            previous("sonnet", "FAIL", Some("b")),
        ],
    );
    assert_eq!(
        d["rules_matched"],
        json!(["opus.attempt", "escalate.sonnet_to_opus"])
    );
}

#[test]
fn a_repeated_fingerprint_moves_to_opus() {
    let mut cfg = config();
    cfg["escalation"]["sonnet_fails_to_opus"] = json!(9);
    let d = decide(
        &handoff(TWO),
        &cfg,
        clean(),
        &[
            previous("sonnet", "FAIL", Some("c")),
            previous("sonnet", "FAIL", Some("c")),
        ],
    );
    assert_eq!(
        d["rules_matched"],
        json!(["opus.attempt", "escalate.sonnet_to_opus"])
    );
    assert_eq!(d["tier"], "opus");
}

#[test]
fn a_fail_on_opus_is_refused_even_after_a_later_attempt() {
    let opus_fail = previous("opus", "FAIL", Some("a"));
    let d = decide(
        &handoff(TWO),
        &config(),
        clean(),
        std::slice::from_ref(&opus_fail),
    );
    assert_eq!(
        (d["status"].as_str(), d["code"].as_str()),
        (Some("refused"), Some("escalation_exhausted"))
    );
    assert!(d.get("tier").is_none());
    let d = decide(
        &handoff(TWO),
        &config(),
        clean(),
        &[opus_fail, previous("sonnet", "NOT_RUN", None)],
    );
    assert_eq!(d["code"], "escalation_exhausted");
}

#[test]
fn a_pin_does_not_lift_an_opus_fail_refusal() {
    let pin =
        |tier: &str| json!({"tier": tier, "pinned_by": "Mary", "decision_id": "d1", "reason": "r"});
    // Pinned to Opus, Opus FAILed on attempt 1: attempt 2 asks instead of routing Opus again.
    let mut doc = handoff(TWO);
    doc["pinned_tier"] = pin("opus");
    let d = decide(
        &doc,
        &config(),
        clean(),
        &[previous("opus", "FAIL", Some("a"))],
    );
    assert_eq!(
        (d["status"].as_str(), d["code"].as_str()),
        (Some("refused"), Some("escalation_exhausted"))
    );
    // Pinned to Haiku on an auth file after an Opus FAIL: still a refusal.
    let mut doc = handoff(&["app/Http/Middleware/Auth.php"]);
    doc["pinned_tier"] = pin("haiku");
    let d = decide(
        &doc,
        &config(),
        clean(),
        &[previous("opus", "FAIL", Some("a"))],
    );
    assert_eq!(d["code"], "escalation_exhausted");
    assert!(d.get("tier").is_none());
}

#[test]
fn spent_budgets_refuse() {
    let doc = handoff(TWO);
    let three = [
        previous("sonnet", "FAIL", Some("a")),
        previous("sonnet", "FAIL", Some("b")),
        previous("sonnet", "FAIL", Some("c")),
    ];
    assert_eq!(
        decide(&doc, &config(), clean(), &three)["code"],
        "budget_exhausted"
    );

    let same = [
        previous("sonnet", "FAIL", Some("d")),
        previous("sonnet", "FAIL", Some("d")),
        previous("sonnet", "FAIL", Some("d")),
    ];
    let mut cfg = config();
    cfg["budget"]["attempts_per_task"] = json!(9);
    assert_eq!(
        decide(&doc, &cfg, clean(), &same)["code"],
        "budget_exhausted"
    );
}

#[test]
fn a_pinned_tier_beats_the_rules_but_not_the_budget() {
    let mut doc = handoff(TWO);
    doc["pinned_tier"] =
        json!({"tier": "haiku", "pinned_by": "Mary", "decision_id": "d1", "reason": "cheap"});
    let d = decide(&doc, &config(), clean(), &[]);
    assert_eq!(rule(&d), (Some("haiku"), Some("pinned")));
    assert_eq!(d["reason"], "Mary pinned Haiku.");
    let spent = [
        previous("haiku", "FAIL", Some("a")),
        previous("haiku", "FAIL", Some("b")),
        previous("haiku", "FAIL", Some("c")),
    ];
    assert_eq!(
        decide(&doc, &config(), clean(), &spent)["code"],
        "budget_exhausted"
    );
}

#[test]
fn a_pin_never_lowers_a_change_in_a_sensitive_area() {
    let mut doc = handoff(&["app/Http/Controllers/Auth/LoginController.php"]);
    doc["sensitive"]["areas"] = json!(["auth"]);
    doc["pinned_tier"] =
        json!({"tier": "haiku", "pinned_by": "Mary", "decision_id": "d1", "reason": "cheap"});
    let d = decide(&doc, &config(), clean(), &[]);
    assert_eq!(rule(&d), (Some("opus"), Some("opus.sensitive")));
    assert_eq!(d["rules_matched"][0], "pinned");
    assert!(
        d["reason"]
            .as_str()
            .unwrap()
            .contains("A pin does not lower a change in a sensitive area")
    );
    // A pin to the same tier or higher still wins.
    doc["pinned_tier"]["tier"] = json!("opus");
    assert_eq!(
        rule(&decide(&doc, &config(), clean(), &[])),
        (Some("opus"), Some("pinned"))
    );
    // Without a sensitive area a lower pin wins, as before.
    let mut plain = handoff(TWO);
    plain["pinned_tier"] =
        json!({"tier": "haiku", "pinned_by": "Mary", "decision_id": "d1", "reason": "cheap"});
    assert_eq!(
        rule(&decide(&plain, &config(), clean(), &[])),
        (Some("haiku"), Some("pinned"))
    );
}

#[test]
fn a_pin_must_be_structurally_complete() {
    let good =
        json!({"tier": "haiku", "pinned_by": "Mary", "decision_id": "d1", "reason": "cheap"});
    let bad_pins = [
        json!({"tier": "haiku", "pinned_by": "Mary"}),
        json!({"tier": "haiku", "pinned_by": "Mary", "decision_id": "", "reason": "cheap"}),
        json!({"tier": "haiku", "pinned_by": "Mary", "decision_id": "d1", "reason": ""}),
        json!({"tier": "haiku", "pinned_by": "", "decision_id": "d1", "reason": "cheap"}),
        json!({"tier": "haiku", "pinned_by": "Mary", "decision_id": "d1", "reason": "cheap", "extra": 1}),
        json!({"tier": "gold", "pinned_by": "Mary", "decision_id": "d1", "reason": "cheap"}),
    ];
    // No sensitive area, so the haiku pin is the route (a pin never lowers a sensitive change).
    let mut doc = handoff(TWO);
    doc["pinned_tier"] = good;
    assert_eq!(decide(&doc, &config(), clean(), &[])["rule"], "pinned");
    for pin in bad_pins {
        doc["pinned_tier"] = pin.clone();
        let d = decide(&doc, &config(), clean(), &[]);
        assert_eq!(d["code"], "missing_field", "{pin}");
        assert_eq!(d["missing"], json!(["handoff.pinned_tier"]), "{pin}");
    }
}

#[test]
fn a_missing_baseline_refuses_before_any_tier() {
    let d = decide(&small(), &config(), Baseline::missing(), &[]);
    assert_eq!(d["code"], "missing_field");
    assert_eq!(
        d["missing"],
        json!(["inputs.tarpit_baseline.receipt_sha256"])
    );
}

#[test]
fn a_baseline_without_a_receipt_counts_as_missing() {
    let baseline: Baseline = serde_json::from_value(
        json!({"status": "clean", "receipt_sha256": null, "accidental": []}),
    )
    .unwrap();
    assert_eq!(
        decide(&small(), &config(), baseline, &[])["code"],
        "missing_field"
    );
}

#[test]
fn an_inconsistent_baseline_refuses() {
    let receipt = sha256_hex(b"r");
    let cases = [
        json!({"status": "clean", "receipt_sha256": receipt, "accidental": [finding()]}),
        json!({"status": "accidental_found", "receipt_sha256": receipt, "accidental": []}),
    ];
    for case in cases {
        let baseline: Baseline = serde_json::from_value(case.clone()).unwrap();
        let d = decide(&small(), &config(), baseline, &[]);
        assert_eq!(d["code"], "missing_field", "{case}");
        assert_eq!(d["missing"], json!(["inputs.tarpit_baseline"]), "{case}");
    }
    let mut broken = finding();
    broken["code"] = json!("Z");
    let baseline: Baseline = serde_json::from_value(
        json!({"status": "accidental_found", "receipt_sha256": receipt, "accidental": [broken]}),
    )
    .unwrap();
    let produced = try_route(&small(), &config(), baseline, history(&[])).unwrap();
    assert_eq!(
        produced["decision"]["missing"],
        json!(["inputs.tarpit_baseline.accidental"])
    );
    assert_eq!(
        produced["inputs"]["tarpit_baseline"]["accidental"],
        json!([])
    );
}

#[test]
fn findings_that_are_not_findings_do_not_parse() {
    let bad = json!({"status": "accidental_found", "receipt_sha256": sha256_hex(b"r"), "accidental": [1]});
    assert!(serde_json::from_value::<Baseline>(bad).is_err());
}

#[test]
fn accidental_complexity_sends_opus_and_turning_the_rule_off_leaves_sonnet() {
    let baseline: Baseline = serde_json::from_value(json!({"status": "accidental_found",
        "receipt_sha256": sha256_hex(b"r"), "accidental": [finding()]}))
    .unwrap();
    let doc = handoff(TWO);
    assert_eq!(
        decide(&doc, &config(), baseline.clone(), &[])["rule"],
        "opus.tarpit_accidental"
    );
    let mut cfg = config();
    cfg["opus"]["on_tarpit_accidental"] = json!(false);
    assert_eq!(decide(&doc, &cfg, baseline, &[])["rule"], "sonnet.default");
}

#[test]
fn a_diverged_change_goes_to_opus_while_its_rules_are_on() {
    let mut doc = handoff(TWO);
    doc["change"]["verdict"] = json!("diverged");
    doc["mapping"]["confirmed_by"] = json!("person");
    doc["mapping"]["person"] = json!("Mary");
    let d = decide(&doc, &config(), clean(), &[]);
    assert_eq!(
        (d["tier"].as_str(), &d["rules_matched"]),
        (
            Some("opus"),
            &json!(["opus.diverged", "opus.person_mapping"])
        )
    );
    // Turning one rule off leaves the other.
    let mut cfg = config();
    cfg["opus"]["on_diverged"] = json!(false);
    assert_eq!(
        decide(&doc, &cfg, clean(), &[])["rule"],
        "opus.person_mapping"
    );
}

#[test]
fn a_diverged_change_with_its_opus_rules_off_climbs_the_ladder() {
    let mut doc = handoff(TWO);
    doc["change"]["verdict"] = json!("diverged");
    doc["mapping"]["confirmed_by"] = json!("person");
    doc["mapping"]["person"] = json!("Mary");
    let mut cfg = config();
    cfg["opus"]["on_diverged"] = json!(false);
    cfg["opus"]["on_person_mapping"] = json!(false);

    let first = decide(&doc, &cfg, clean(), &[]);
    assert_eq!(
        (first["tier"].as_str(), first["rule"].as_str()),
        (Some("sonnet"), Some("sonnet.default"))
    );
    let one = [previous("sonnet", "FAIL", Some("a"))];
    assert_eq!(decide(&doc, &cfg, clean(), &one)["tier"], "sonnet");
    let two = [
        previous("sonnet", "FAIL", Some("a")),
        previous("sonnet", "FAIL", Some("b")),
    ];
    assert_eq!(decide(&doc, &cfg, clean(), &two)["tier"], "opus");
    let three = [
        previous("sonnet", "FAIL", Some("a")),
        previous("sonnet", "FAIL", Some("b")),
        previous("opus", "FAIL", Some("c")),
    ];
    assert_eq!(decide(&doc, &cfg, clean(), &three)["status"], "refused");

    // The other Opus rules still hold.
    let four = handoff(&["a/1.php", "a/2.php", "a/3.php", "a/4.php"]);
    assert_eq!(decide(&four, &cfg, clean(), &[])["rule"], "opus.files");
}

#[test]
fn the_local_tier_needs_a_model_and_a_local_kind_and_attempt_one() {
    let mut cfg = config();
    cfg["models"]["local"] = json!("qwen3-coder:30b");
    // routing-config 1.1: without `max_authorized_files` the local tier takes one file.
    cfg["local"] = json!({"enabled": true, "change_kinds": ["validation_rule"]});
    let doc = handoff(TWO);
    assert_eq!(decide(&doc, &cfg, clean(), &[])["tier"], "sonnet");
    cfg["local"]["max_authorized_files"] = json!(2);
    let d = decide(&doc, &cfg, clean(), &[]);
    assert_eq!(
        (
            d["tier"].as_str(),
            d["provider"].as_str(),
            d["model"].as_str()
        ),
        (Some("local"), Some("ollama"), Some("qwen3-coder:30b"))
    );
    assert_eq!(
        decide(&doc, &cfg, clean(), &[previous("local", "FAIL", Some("a"))])["tier"],
        "sonnet"
    );
    // The other 1.1 limits: web diff lines, a clean baseline, a person's mapping.
    let mut long = doc.clone();
    long["change"]["web"]["lines_added"] = json!(500);
    assert_ne!(decide(&long, &cfg, clean(), &[])["tier"], "local");
    let accidental: Baseline = serde_json::from_value(json!({"status": "accidental_found",
        "receipt_sha256": sha256_hex(b"r"), "accidental": [finding()]}))
    .unwrap();
    cfg["opus"]["on_tarpit_accidental"] = json!(false);
    assert_ne!(decide(&doc, &cfg, accidental.clone(), &[])["tier"], "local");
    cfg["local"]["require_clean_tarpit_baseline"] = json!(false);
    assert_eq!(decide(&doc, &cfg, accidental, &[])["tier"], "local");
    cfg["models"].as_object_mut().unwrap().remove("local");
    assert_eq!(decide(&doc, &cfg, clean(), &[])["tier"], "sonnet");
}

#[test]
fn a_pin_to_local_without_a_local_model_is_refused() {
    let mut doc = handoff(ONE);
    doc["pinned_tier"] =
        json!({"tier": "local", "pinned_by": "Mary", "decision_id": "d1", "reason": "free"});
    let d = decide(&doc, &config(), clean(), &[]);
    assert_eq!(
        (d["code"].as_str(), d["missing"].clone()),
        (Some("missing_field"), json!(["routing.models.local"]))
    );
}

#[test]
fn the_transport_chooses_the_claude_provider() {
    let mut cfg = config();
    cfg["transport"]["claude"] = json!("anthropic-api");
    let d = decide(&handoff(TWO), &cfg, clean(), &[]);
    assert_eq!(d["provider"], "anthropic-api");
}

#[test]
fn line_counts_that_overflow_or_are_missing_refuse() {
    let mut doc = small();
    doc["change"]["web"]["lines_added"] = json!(u64::MAX);
    doc["change"]["web"]["lines_removed"] = json!(1);
    let d = decide(&doc, &config(), clean(), &[]);
    assert_eq!(d["missing"], json!(["handoff.change.web.lines_added"]));
    let mut doc = small();
    doc["change"]["web"]
        .as_object_mut()
        .unwrap()
        .remove("lines_removed");
    let d = decide(&doc, &config(), clean(), &[]);
    assert_eq!(d["missing"], json!(["handoff.change.web.lines_removed"]));
}

#[test]
fn an_inconsistent_attempt_history_is_an_error() {
    let doc = small();
    let entry = |n: u32| json!({"attempt": n, "run_id": format!("run-a{n}"), "tier": "sonnet", "outcome": "FAIL", "fingerprint": null});
    let attempts = [
        json!({"number": 2, "previous": [entry(1), entry(2), entry(3), entry(4), entry(5)]}),
        json!({"number": 1, "previous": [entry(1), entry(2), entry(3)]}),
        json!({"number": 3, "previous": [entry(2), entry(1)]}),
        json!({"number": 3, "previous": [entry(1), entry(1)]}),
        json!({"number": 0, "previous": []}),
        json!({"number": 2, "previous": [{"attempt": 1, "run_id": "r", "tier": "sonnet", "outcome": "MAYBE", "fingerprint": null}]}),
    ];
    for history in attempts {
        assert!(
            try_route(&doc, &config(), clean(), history.clone()).is_err(),
            "{history}"
        );
    }
}

#[test]
fn the_ledger_shape_r6_writes_is_read() {
    let fingerprint = json!({"digest": "a".repeat(64), "inputs": {"verifiers": ["pest:FAIL"], "error": null,
        "pest": null, "tarpit": [], "false_green": null}});
    let attempts = json!({"number": 3, "previous": [
        {"attempt": 1, "run_id": "mob-412-a1", "tier": "sonnet", "outcome": "FAIL", "fingerprint": fingerprint},
        {"attempt": 2, "run_id": "mob-412-a2", "tier": "sonnet", "outcome": "NOT_RUN", "fingerprint": null},
    ]});
    let produced = try_route(&handoff(TWO), &config(), clean(), attempts.clone()).unwrap();
    assert_eq!(produced["attempt"], attempts);
    assert_eq!(produced["inputs"]["fails_by_tier"]["sonnet"], 1);
    assert_eq!(produced["inputs"]["same_fingerprint_count"], 0);
}

#[test]
fn unknown_keys_and_odd_entries_in_the_hand_off_refuse() {
    let cases: Vec<(Value, &str)> = {
        let mut out = Vec::new();
        let edit = |f: &dyn Fn(&mut Value)| {
            let mut doc = small();
            f(&mut doc);
            doc
        };
        out.push((edit(&|d| d["extra"] = json!(1)), "handoff.extra"));
        out.push((
            edit(&|d| d["change"]["extra"] = json!(1)),
            "handoff.change.extra",
        ));
        out.push((
            edit(&|d| d["change"]["web"]["extra"] = json!(1)),
            "handoff.change.web.extra",
        ));
        out.push((
            edit(&|d| d["mapping"]["extra"] = json!(1)),
            "handoff.mapping.extra",
        ));
        out.push((
            edit(&|d| d["sensitive"]["extra"] = json!(1)),
            "handoff.sensitive.extra",
        ));
        out.push((
            edit(&|d| {
                d["sensitive"]["facts"] = json!([{"area": "auth", "reason": "r", "extra": 1}])
            }),
            "handoff.sensitive.facts.extra",
        ));
        out.push((
            edit(&|d| d["sensitive"]["areas"] = json!(["auth", 7])),
            "handoff.sensitive.areas",
        ));
        out.push((
            edit(&|d| d["mapping"]["native_files"] = json!(["app/Native/Copy.php", 7])),
            "handoff.mapping.native_files",
        ));
        out.push((
            edit(&|d| {
                d["task"]["authorized_files"] = json!(["app\\Http\\Middleware\\Auth.php"]);
                d["mapping"]["native_files"] = json!(["app\\Http\\Middleware\\Auth.php"]);
            }),
            "handoff.task.authorized_files",
        ));
        out.push((
            edit(&|d| {
                d["task"]["authorized_files"] = json!(["app/Http/Middleware/\u{200b}Auth.php"]);
                d["mapping"]["native_files"] = json!(["app/Http/Middleware/\u{200b}Auth.php"]);
            }),
            "handoff.task.authorized_files",
        ));
        out
    };
    for (doc, path) in cases {
        let d = decide(&doc, &config(), clean(), &[]);
        assert_eq!(d["code"], "missing_field", "{path}");
        assert!(
            d["missing"].as_array().unwrap().contains(&json!(path)),
            "{path}: {d}"
        );
    }
}

#[test]
fn a_bad_routed_at_or_hand_off_id_has_no_route() {
    let cfg = serde_json::to_vec(&config()).unwrap();
    let bad = br#"{"handoff_id": "nope"}"#;
    let request = |bytes: &[u8], routed_at: Option<&str>| {
        route(&Request {
            handoff_bytes: bytes,
            config_bytes: &cfg,
            baseline: clean(),
            attempts: Attempts::first(),
            routed_at: routed_at.map(String::from),
            current_files: None,
        })
    };
    assert!(request(bad, None).is_err());
    let good = serde_json::to_vec(&small()).unwrap();
    assert!(request(&good, Some("yesterday")).is_err());
    assert!(request(&good, Some("2026-12-21T19:02:00Z")).is_ok());
}

/// handoff 1.1: a `device_check` hand-off (a one-branch repository whose device run failed at
/// prove-the-gap) is routed as `missing`: the native build lacks the behavior.
#[test]
fn a_device_check_hand_off_is_routed_like_missing() {
    let device_check = fixture("fixtures/handoff/device-check.json");
    let mut missing = device_check.clone();
    missing["change"]["verdict"] = json!("missing");
    let d = decide(&device_check, &config(), clean(), &[]);
    let m = decide(&missing, &config(), clean(), &[]);
    assert_eq!(rule(&d), (Some("sonnet"), Some("sonnet.default")), "{d}");
    assert_eq!(rule(&d), rule(&m));
    assert_eq!(d["rules_matched"], m["rules_matched"]);
    assert!(
        d["reason"]
            .as_str()
            .unwrap_or("")
            .starts_with("Verdict device_check (routed as missing),"),
        "{d}"
    );

    let mut small = small();
    small["change"]["verdict"] = json!("device_check");
    assert_eq!(
        rule(&decide(&small, &config(), clean(), &[])),
        (Some("haiku"), Some("haiku.small"))
    );
}

/// Tier zero stays for `missing`: a device check is never routed to the local model.
#[test]
fn a_device_check_never_goes_to_the_local_tier() {
    let mut cfg = config();
    cfg["models"]["local"] = json!("qwen3-coder:30b");
    cfg["local"] = json!({"enabled": true, "change_kinds": ["validation_rule"]});
    let mut doc = handoff(ONE);
    assert_eq!(decide(&doc, &cfg, clean(), &[])["tier"], "local");
    doc["change"]["verdict"] = json!("device_check");
    assert_ne!(decide(&doc, &cfg, clean(), &[])["tier"], "local");
}
