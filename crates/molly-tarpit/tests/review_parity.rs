//! The Rust reviewer against the corpus PHP's reviewer generated.
//!
//! `resources/parity/tarpit-review/expected.json` is written by
//! `php scripts/parity/tarpit-review.php --reference=<export of PR #159's head> --write` from
//! `inputs.json` and `replies.json` beside it. It holds the exact prompt bytes of both PHP
//! framings, the encoded review input, how each reply decodes and whether `ReviewChanges`
//! accepts it.

use std::path::PathBuf;

use molly_phpjson::{Options, encode};
use molly_tarpit::{Files, decode, observations, prompt, validate};
use serde_json::Value;

fn corpus(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../resources/parity/tarpit-review")
        .join(name);
    let text = std::fs::read_to_string(&path).expect("the corpus file is readable");
    serde_json::from_str(&text).expect("the corpus file is JSON")
}

fn files(value: &Value) -> Files {
    value
        .as_object()
        .expect("files are an object")
        .iter()
        .map(|(path, text)| {
            (
                path.clone(),
                text.as_str().map(|text| text.as_bytes().to_vec()),
            )
        })
        .collect()
}

fn php_json(value: &molly_phpjson::Value) -> String {
    encode(
        value,
        Options {
            preserve_zero_fraction: true,
            ..Options::default()
        },
    )
    .expect("encodes")
}

#[test]
fn the_corpus_names_the_reference_commit() {
    assert_eq!(
        corpus("expected.json")["reference_commit"],
        "1dffd255aa5f819f2a7849c5e1acb73affa495a9"
    );
}

#[test]
fn prompts_match_php_byte_for_byte() {
    let expected = corpus("expected.json");
    assert_eq!(
        prompt::chat_system(),
        expected["system_chat"].as_str().unwrap()
    );
    assert_eq!(
        prompt::single_prefix(),
        expected["amp_prefix"].as_str().unwrap()
    );
}

#[test]
fn review_input_matches_php_byte_for_byte() {
    let expected = corpus("expected.json");
    let inputs = corpus("inputs.json");
    for (case, want) in inputs
        .as_array()
        .unwrap()
        .iter()
        .zip(expected["inputs"].as_array().unwrap())
    {
        let name = case["name"].as_str().unwrap();
        let (before, after) = (files(&case["before"]), files(&case["after"]));
        let structure = if case["structure"].is_null() {
            observations::unmeasured(&before, &after, observations::NOT_SUPPLIED)
        } else {
            case["structure"].clone()
        };
        let input = molly_tarpit::input::encode(
            case["task"].as_str().unwrap(),
            &structure,
            &before,
            &after,
        )
        .expect("UTF-8 input");
        assert_eq!(input, want["input"].as_str().unwrap(), "input of {name}");

        let packet = if case["structure"].is_null() {
            observations::unmeasured(&before, &after, "x")
        } else {
            case["structure"].clone()
        };
        assert_eq!(
            observations::problem(&packet, &before, &after),
            want["problem"].as_str().map(str::to_owned),
            "problem of {name}"
        );
    }
}

#[test]
fn replies_decode_and_validate_as_php() {
    let expected = corpus("expected.json");
    let replies = corpus("replies.json");
    let mut mismatches = Vec::new();
    for (case, want) in replies["cases"]
        .as_array()
        .unwrap()
        .iter()
        .zip(expected["replies"].as_array().unwrap())
    {
        let name = case["name"].as_str().unwrap();
        assert_eq!(Some(name), want["name"].as_str());
        let context = &replies["contexts"][case["context"].as_str().unwrap()];
        let (before, after) = (files(&context["before"]), files(&context["after"]));
        let structure = if context["structure"].is_null() {
            observations::unmeasured(&before, &after, observations::NOT_SUPPLIED)
        } else {
            context["structure"].clone()
        };
        let text = case["text"].as_str().unwrap();

        let decoded = decode::chat(text);
        if php_json(&decoded) != want["decoded"].as_str().unwrap() {
            mismatches.push(format!("{name}: chat decode"));
        }
        let single = decode::single(text).map(|value| php_json(&value));
        if single.as_deref() != want["amp_decoded"].as_str() {
            mismatches.push(format!("{name}: single decode"));
        }

        let valid = validate::structure(&decoded).filter(|valid| {
            validate::findings_match_files(&valid.findings, &after)
                && observations::citations_match(&valid.findings, &structure)
        });
        if valid.is_some() != want["valid"].as_bool().unwrap() {
            mismatches.push(format!("{name}: valid is {}", valid.is_some()));
        }
        if let Some(valid) = valid {
            let summary = observations::summary(&structure, &valid.findings);
            if summary != want["summary"] {
                mismatches.push(format!("{name}: summary {summary}"));
            }
        }
    }
    assert!(mismatches.is_empty(), "differs from PHP: {mismatches:#?}");
}
