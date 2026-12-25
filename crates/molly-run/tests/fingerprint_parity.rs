//! The Rust failure fingerprint against the PHP one, case by case.
//!
//! `resources/parity/fingerprint/expected.json` is written by
//! `php scripts/parity/fingerprint.php --write` from `cases.json`, running the real
//! `FingerprintRunFailure`. Every digest and every inputs text must match byte for byte.

use std::path::{Path, PathBuf};

use molly_run::budget::fingerprint::{of_json, of_value};
use molly_verify::sha256_hex;
use serde_json::Value;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn expected() -> Value {
    let path = root().join("resources/parity/fingerprint/expected.json");
    serde_json::from_slice(&std::fs::read(path).expect("expected.json")).expect("json")
}

#[test]
fn every_case_matches_php_byte_for_byte() {
    let corpus = expected();
    let cases = corpus["cases"].as_array().expect("cases");
    assert!(cases.len() >= 40, "the corpus has {} cases", cases.len());
    for case in cases {
        let name = case["name"].as_str().expect("name");
        let report = case["report_json"].as_str().expect("report_json");
        let got = of_json(report);
        if case["error"] == "TypeError" {
            assert!(
                got.is_err(),
                "{name}: PHP throws a TypeError, Rust must refuse"
            );
            continue;
        }
        let got = got.unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(
            got.inputs,
            case["inputs_json"].as_str().expect("inputs"),
            "{name}: inputs"
        );
        assert_eq!(
            got.digest,
            case["digest"].as_str().expect("digest"),
            "{name}: digest"
        );
    }
}

#[test]
fn the_corpus_was_made_from_the_php_that_is_here() {
    let corpus = expected();
    for source in corpus["sources"].as_array().expect("sources") {
        let path = source["path"].as_str().expect("path");
        let bytes = std::fs::read(root().join(path)).expect("source");
        assert_eq!(
            sha256_hex(&bytes),
            source["sha256"].as_str().expect("sha256"),
            "{path} changed. Run: php scripts/parity/fingerprint.php --write"
        );
    }
    let cases =
        std::fs::read(root().join("resources/parity/fingerprint/cases.json")).expect("cases");
    assert_eq!(
        sha256_hex(&cases),
        corpus["cases_sha256"].as_str().expect("cases_sha256"),
        "cases.json changed. Run: php scripts/parity/fingerprint.php --write"
    );
}

#[test]
fn a_reworded_failure_keeps_its_fingerprint() {
    let corpus = expected();
    let digest = |name: &str| {
        corpus["cases"]
            .as_array()
            .expect("cases")
            .iter()
            .find(|case| case["name"] == name)
            .and_then(|case| case["digest"].as_str())
            .expect("case")
            .to_owned()
    };
    assert_eq!(digest("reworded-failure-a"), digest("reworded-failure-b"));
    assert_ne!(digest("reworded-failure-a"), digest("everything"));
}

/// The contract's example (`fixtures/run-result/full.json`, `stop.fingerprint`): its inputs
/// are what the port makes from this report. Its digest is not the digest of its inputs.
/// PHP gives `376c22e6...` for these inputs, and the fixture says `00ec66d3...`
/// (`docs/rust/wave1/contract-issues/r6.md`).
#[test]
fn the_inputs_of_the_wave_zero_fixture_are_made_from_this_report() {
    let fixture: Value = serde_json::from_slice(
        &std::fs::read(root().join("contracts/wave0/fixtures/run-result/full.json"))
            .expect("fixture"),
    )
    .expect("json");
    let fingerprint = &fixture["stop"]["fingerprint"];
    let report = serde_json::json!({
        "verification_outcomes": {"pest": {"state": "FAIL"}},
        "verification": {
            "reason": "tests_failed",
            "failing_tests": [{"file": "CheckoutConsentTest.php", "name": "it asks for consent before charging", "kind": ""}]
        }
    });
    let got = of_value(&report).expect("fingerprint");
    assert_eq!(got.inputs_value(), fingerprint["inputs"]);
    // Checked against `php -r 'echo hash("sha256", json_encode($inputs, JSON_UNESCAPED_SLASHES));'`.
    assert_eq!(
        got.digest,
        "376c22e663cca10376528c3a9903a003f29e7ca650b3977c2075c0f9caf2214a"
    );
    // Contracts revision 3 replaced the fixture's placeholder digest with the real one.
    assert_eq!(got.digest, fingerprint["digest"].as_str().expect("digest"));
}
