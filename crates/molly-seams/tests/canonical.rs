//! `canonical_json` against `PackFiles::canonical(json_decode($input, true))` on main.
//! Each expected string is what PHP produced for the same input (Dec 8, 2026).

use molly_seams::canonical_json;
use serde_json::Value;

#[test]
fn php_case_0() {
    let value: Value = serde_json::from_str("{\"b\":1,\"a\":2}").expect("valid JSON");
    assert_eq!(canonical_json(&value), "{\"a\":2,\"b\":1}");
}

#[test]
fn php_case_1() {
    let value: Value = serde_json::from_str("{}").expect("valid JSON");
    assert_eq!(canonical_json(&value), "[]");
}

#[test]
fn php_case_2() {
    let value: Value = serde_json::from_str("[]").expect("valid JSON");
    assert_eq!(canonical_json(&value), "[]");
}

#[test]
fn php_case_3() {
    let value: Value =
        serde_json::from_str("{\"z\":{\"y\":[3,{\"d\":1,\"c\":2}],\"x\":null},\"a\":\"/path/é\"}")
            .expect("valid JSON");
    assert_eq!(
        canonical_json(&value),
        "{\"a\":\"/path/é\",\"z\":{\"x\":null,\"y\":[3,{\"c\":2,\"d\":1}]}}"
    );
}

#[test]
fn php_case_4() {
    let value: Value = serde_json::from_str("{\"0\":\"a\",\"1\":\"b\"}").expect("valid JSON");
    assert_eq!(canonical_json(&value), "[\"a\",\"b\"]");
}

#[test]
fn php_case_5() {
    let value: Value = serde_json::from_str("{\"1\":\"b\",\"0\":\"a\"}").expect("valid JSON");
    assert_eq!(canonical_json(&value), "[\"a\",\"b\"]");
}

#[test]
fn php_case_6() {
    let value: Value =
        serde_json::from_str("{\"10\":\"x\",\"2\":\"y\",\"1\":\"z\"}").expect("valid JSON");
    assert_eq!(
        canonical_json(&value),
        "{\"1\":\"z\",\"10\":\"x\",\"2\":\"y\"}"
    );
}

#[test]
fn php_case_7() {
    let value: Value =
        serde_json::from_str("{\"B\":1,\"a\":2,\"_\":3,\"A\":4}").expect("valid JSON");
    assert_eq!(canonical_json(&value), "{\"A\":4,\"B\":1,\"_\":3,\"a\":2}");
}

#[test]
fn php_case_8() {
    let value: Value =
        serde_json::from_str("[1.5,1.0,-0.25,0,true,false,null]").expect("valid JSON");
    assert_eq!(canonical_json(&value), "[1.5,1.0,-0.25,0,true,false,null]");
}

#[test]
fn php_case_9() {
    let value: Value = serde_json::from_str("\"line\\u2028sep\\u2029end\"").expect("valid JSON");
    assert_eq!(canonical_json(&value), "\"line\\u2028sep\\u2029end\"");
}

#[test]
fn php_case_10() {
    let value: Value =
        serde_json::from_str("\"ctl\\u0001\\u001f\\t\\n\\\"\\\\\"").expect("valid JSON");
    assert_eq!(
        canonical_json(&value),
        "\"ctl\\u0001\\u001f\\t\\n\\\"\\\\\""
    );
}

#[test]
fn php_case_11() {
    let value: Value = serde_json::from_str("{\"k\":{}}").expect("valid JSON");
    assert_eq!(canonical_json(&value), "{\"k\":[]}");
}

#[test]
fn php_case_12() {
    let value: Value = serde_json::from_str("{\"list\":[{}]}").expect("valid JSON");
    assert_eq!(canonical_json(&value), "{\"list\":[[]]}");
}
