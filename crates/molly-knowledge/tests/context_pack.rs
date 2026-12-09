// Generated from the PHP classes at e66a8ca62e2d by the molly-queue MME-9513 catalog builder.
// Expected values are PHP outputs; do not edit them by hand.

use molly_knowledge::context_pack::{ContextPack, SCHEMA};

#[allow(clippy::type_complexity)]
const CASES: &[(&str, Option<&str>, &str, &str, &str, bool, &str)] = &[
    (
        "advisory",
        Some("11"),
        "{\"prompt_digest\":\"d1\",\"files\":[\"app/Http/Kernel.php\"],\"test_path\":\"tests/Feature/A.php\",\"needles\":[\"route\"],\"concepts\":[\"routing\"]}",
        "[{\"concept\":\"routing\",\"matched\":true,\"truncated\":false,\"selection_reason\":\"needle\",\"nodes\":[{\"id\":\"n1\"}],\"edges\":[],\"sources\":[{\"id\":\"s1\"}],\"extra\":\"kept in items only\"},{\"concept\":\"middleware\",\"matched\":false,\"truncated\":true,\"selection_reason\":\"concept\",\"nodes\":[],\"edges\":[{\"id\":\"e1\"}],\"sources\":[]}]",
        "two neighborhoods",
        true,
        "{\"schema\":\"molly.context_pack.v1\",\"status\":\"advisory\",\"version\":\"11\",\"query\":{\"prompt_digest\":\"d1\",\"files\":[\"app/Http/Kernel.php\"],\"test_path\":\"tests/Feature/A.php\",\"needles\":[\"route\"],\"concepts\":[\"routing\"]},\"items\":[{\"concept\":\"routing\",\"matched\":true,\"truncated\":false,\"selection_reason\":\"needle\",\"nodes\":[{\"id\":\"n1\"}],\"edges\":[],\"sources\":[{\"id\":\"s1\"}],\"extra\":\"kept in items only\"},{\"concept\":\"middleware\",\"matched\":false,\"truncated\":true,\"selection_reason\":\"concept\",\"nodes\":[],\"edges\":[{\"id\":\"e1\"}],\"sources\":[]}],\"concepts\":[\"routing\",\"middleware\"],\"neighborhoods\":[{\"concept\":\"routing\",\"matched\":true,\"truncated\":false,\"selection_reason\":\"needle\",\"nodes\":[{\"id\":\"n1\"}],\"edges\":[],\"sources\":[{\"id\":\"s1\"}]},{\"concept\":\"middleware\",\"matched\":false,\"truncated\":true,\"selection_reason\":\"concept\",\"nodes\":[],\"edges\":[{\"id\":\"e1\"}],\"sources\":[]}],\"reason\":\"two neighborhoods\"}",
    ),
    (
        "empty",
        None,
        "{\"prompt_digest\":\"d2\",\"files\":[],\"test_path\":\"\",\"needles\":[],\"concepts\":[]}",
        "[]",
        "no concepts matched",
        true,
        "{\"schema\":\"molly.context_pack.v1\",\"status\":\"empty\",\"version\":null,\"query\":{\"prompt_digest\":\"d2\",\"files\":[],\"test_path\":\"\",\"needles\":[],\"concepts\":[]},\"items\":[],\"concepts\":[],\"neighborhoods\":[],\"reason\":\"no concepts matched\"}",
    ),
    (
        "unavailable",
        None,
        "{\"prompt_digest\":\"d3\",\"files\":[],\"test_path\":\"\",\"needles\":[],\"concepts\":[\"x\"]}",
        "[]",
        "graph missing",
        true,
        "{\"schema\":\"molly.context_pack.v1\",\"status\":\"unavailable\",\"version\":null,\"query\":{\"prompt_digest\":\"d3\",\"files\":[],\"test_path\":\"\",\"needles\":[],\"concepts\":[\"x\"]},\"items\":[],\"concepts\":[],\"neighborhoods\":[],\"reason\":\"graph missing\"}",
    ),
    (
        "bogus",
        Some("11"),
        "{\"prompt_digest\":\"d4\",\"files\":[],\"test_path\":\"\",\"needles\":[],\"concepts\":[]}",
        "[]",
        "bad",
        false,
        "CONTEXT_PACK_STATUS_INVALID: status must be advisory, empty, or unavailable.",
    ),
    (
        "",
        Some("11"),
        "{\"prompt_digest\":\"d5\",\"files\":[],\"test_path\":\"\",\"needles\":[],\"concepts\":[]}",
        "[]",
        "bad",
        false,
        "CONTEXT_PACK_STATUS_INVALID: status must be advisory, empty, or unavailable.",
    ),
    (
        "Advisory",
        Some("11"),
        "{\"prompt_digest\":\"d6\",\"files\":[],\"test_path\":\"\",\"needles\":[],\"concepts\":[]}",
        "[]",
        "bad",
        false,
        "CONTEXT_PACK_STATUS_INVALID: status must be advisory, empty, or unavailable.",
    ),
];

#[test]
fn packs_match_php() {
    for (status, version, query, items, reason, ok, want) in CASES {
        let got = ContextPack::new(
            status,
            *version,
            serde_json::from_str(query).unwrap(),
            serde_json::from_str(items).unwrap(),
            reason,
        );
        if *ok {
            let pack = got.unwrap_or_else(|e| panic!("{status}: {e}"));
            assert_eq!(
                serde_json::to_string(&pack.to_value()).unwrap(),
                *want,
                "{status}"
            );
        } else {
            assert_eq!(got.err().as_deref(), Some(*want), "{status:?}");
        }
    }
}

#[test]
fn schema_name_matches_php() {
    assert_eq!(SCHEMA, "molly.context_pack.v1");
}
