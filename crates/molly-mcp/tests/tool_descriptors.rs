// Generated from the PHP classes at e66a8ca62e2d by the molly-queue catalog builder.
// Expected values are PHP outputs; do not edit them by hand.

use molly_mcp::tool_descriptors::descriptor;

const TOOLS: &[(&str, &str, &str, bool)] = &[
    (
        "guide",
        "molly_guide",
        "Read the offline planning graph, or a source passage with its citation, pinned revision, and digest. No network request is made.",
        true,
    ),
    (
        "connections",
        "molly_connections",
        "Read Amp threads linked to a task nickname or UUID, including prior exact associations. By default, read current Amp executor status. stored=true reads only saved user links and leaves connection state unknown. No work starts, no target is selected, and an Amp executor is not a verified Orb identity.",
        true,
    ),
    (
        "knowledge",
        "molly_knowledge",
        "Read a small, version-matched neighborhood from Molly's local Laravel, NativePHP, or tarpit knowledge graph. Results contain source provenance for every node and relationship. Index with molly:knowledge:index laravel, nativephp, or tarpit. NativePHP Desktop v2 and Mobile v4 stay separate. Tarpit notes are not a quality score. Project graphs are separate and use molly:project:index.",
        true,
    ),
];

#[test]
fn descriptors_match_php() {
    for (tool, name, description, read_only) in TOOLS {
        let d = descriptor(tool).unwrap_or_else(|| panic!("no descriptor for {tool}"));
        assert_eq!(
            (d.name, d.description, d.read_only),
            (*name, *description, *read_only),
            "{tool}"
        );
    }
}

#[test]
fn unknown_tool_has_no_descriptor() {
    assert!(descriptor("molly_task").is_none());
    assert!(descriptor("").is_none());
}
