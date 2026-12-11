// Generated from the PHP classes at e66a8ca62e2d by the molly-queue MME-9513 catalog builder.
// Expected values are PHP outputs; do not edit them by hand.

use molly_knowledge::graph_result::GraphResult;

const CASES: &[(&str, &str, &str, &str, &str, bool, &str)] = &[
    (
        "laravel",
        "11",
        "routing",
        "[{\"id\":\"n1\",\"label\":\"Route\"},{\"id\":\"n2\",\"label\":\"Controller\"}]",
        "[{\"from\":\"n1\",\"to\":\"n2\",\"relation\":\"routes_to\"}]",
        true,
        "{\"namespace\":\"laravel\",\"version\":\"11\",\"concept\":\"routing\",\"nodes\":[{\"id\":\"n1\",\"label\":\"Route\"},{\"id\":\"n2\",\"label\":\"Controller\"}],\"edges\":[{\"from\":\"n1\",\"to\":\"n2\",\"relation\":\"routes_to\"}],\"truncated\":true}",
    ),
    (
        "project",
        "abc",
        "users",
        "[]",
        "[]",
        false,
        "{\"namespace\":\"project\",\"version\":\"abc\",\"concept\":\"users\",\"nodes\":[],\"edges\":[],\"truncated\":false}",
    ),
    (
        "p",
        "v",
        "café/型",
        "[{\"id\":\"x\",\"metadata\":{\"path\":\"app/Models/User.php\",\"line\":12}}]",
        "[]",
        false,
        "{\"namespace\":\"p\",\"version\":\"v\",\"concept\":\"café/型\",\"nodes\":[{\"id\":\"x\",\"metadata\":{\"path\":\"app/Models/User.php\",\"line\":12}}],\"edges\":[],\"truncated\":false}",
    ),
];

#[test]
fn to_value_matches_php() {
    for (ns, version, concept, nodes, edges, truncated, want) in CASES {
        let r = GraphResult {
            namespace: ns.to_string(),
            version: version.to_string(),
            concept: concept.to_string(),
            nodes: serde_json::from_str(nodes).unwrap(),
            edges: serde_json::from_str(edges).unwrap(),
            truncated: *truncated,
        };
        assert_eq!(serde_json::to_string(&r.to_value()).unwrap(), *want);
    }
}
