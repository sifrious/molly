// Generated from the PHP classes at e66a8ca62e2d by the molly-queue MME-9513 catalog builder.
// Expected values are PHP outputs; do not edit them by hand.

use molly_knowledge::record_ids::{edge_id, node_id, source_id};

const NODES: &[[&str; 5]] = &[
    [
        "laravel",
        "11",
        "concept",
        "routing",
        "a3d436658747d2964399145fedb6f66d2b4943df341a2a4dbeb499f640ee3f22",
    ],
    [
        "project",
        "4f2a9c1",
        "file",
        "app/Models/User.php",
        "d14011c5e5e7d53cc3915c5c61f5757583aad3eaf919e00b0ecf8128072aec4c",
    ],
    [
        "",
        "",
        "",
        "",
        "709e80c88487a2411e1ee4dfb9f22a861492d20c4765150c0c794abd70f8147c",
    ],
    [
        "a",
        "b\u{0}c",
        "d",
        "e",
        "6cf635c05ee76ff433ba00d3819c2154a81aa910c78ef711fc7a3c14fa5cc38d",
    ],
    [
        "a\u{0}b",
        "c",
        "d",
        "e",
        "6cf635c05ee76ff433ba00d3819c2154a81aa910c78ef711fc7a3c14fa5cc38d",
    ],
    [
        "café",
        "naïve",
        "型",
        "🚀",
        "1330ee08e487d80d5702da927868ee3b2ee6444783dea053411babe34c6cb8c0",
    ],
    [
        "tarpit",
        "1",
        "finding",
        "F1:src/Foo.php:12",
        "63fca9bc6cf8905a2d788e16eb8e46230630bde67a2639374b90c220bbe1284d",
    ],
];

const SOURCES: &[[&str; 5]] = &[
    [
        "laravel",
        "11",
        "concept",
        "routing",
        "a3d436658747d2964399145fedb6f66d2b4943df341a2a4dbeb499f640ee3f22",
    ],
    [
        "project",
        "4f2a9c1",
        "file",
        "app/Models/User.php",
        "d14011c5e5e7d53cc3915c5c61f5757583aad3eaf919e00b0ecf8128072aec4c",
    ],
    [
        "",
        "",
        "",
        "",
        "709e80c88487a2411e1ee4dfb9f22a861492d20c4765150c0c794abd70f8147c",
    ],
    [
        "a",
        "b\u{0}c",
        "d",
        "e",
        "6cf635c05ee76ff433ba00d3819c2154a81aa910c78ef711fc7a3c14fa5cc38d",
    ],
    [
        "a\u{0}b",
        "c",
        "d",
        "e",
        "6cf635c05ee76ff433ba00d3819c2154a81aa910c78ef711fc7a3c14fa5cc38d",
    ],
    [
        "café",
        "naïve",
        "型",
        "🚀",
        "1330ee08e487d80d5702da927868ee3b2ee6444783dea053411babe34c6cb8c0",
    ],
    [
        "tarpit",
        "1",
        "finding",
        "F1:src/Foo.php:12",
        "63fca9bc6cf8905a2d788e16eb8e46230630bde67a2639374b90c220bbe1284d",
    ],
];

const EDGES: &[[&str; 6]] = &[
    [
        "laravel",
        "11",
        "depends_on",
        "a",
        "b",
        "2b745a5000f916780a6cc2461fe23636d2880d6044a2f8e16f6292a9f8a5d163",
    ],
    [
        "",
        "",
        "",
        "",
        "",
        "df3f619804a92fdb4057192dc43dd748ea778adc52bc498ce80524c014b81119",
    ],
    [
        "p",
        "v",
        "calls",
        "x\u{0}y",
        "z",
        "6cce46f0a7f545d591d274625d07564fc283754e00b547ee06f42cbd94578604",
    ],
    [
        "p",
        "v",
        "calls",
        "x",
        "\u{0}yz",
        "f406fbd8a04a541fd53d84f5c85ca01f55620f2c735395857369d61727321c87",
    ],
    [
        "laravel",
        "11",
        "routes_to",
        "GET /users",
        "UserController@index",
        "f71bee48accde7fa77b237a6c2162759337d23525e4dc72714519be65cedf3ae",
    ],
];

#[test]
fn node_ids_match_php() {
    for [ns, version, kind, key, want] in NODES {
        assert_eq!(
            node_id(ns, version, kind, key),
            *want,
            "{ns:?} {version:?} {kind:?} {key:?}"
        );
    }
}

#[test]
fn source_ids_match_php() {
    for [ns, version, kind, key, want] in SOURCES {
        assert_eq!(
            source_id(ns, version, kind, key),
            *want,
            "{ns:?} {version:?} {kind:?} {key:?}"
        );
    }
}

#[test]
fn edge_ids_match_php() {
    for [ns, version, relation, from, to, want] in EDGES {
        assert_eq!(
            edge_id(ns, version, relation, from, to),
            *want,
            "{relation:?} {from:?} {to:?}"
        );
    }
}

#[test]
fn ids_are_lowercase_hex_sha256() {
    let id = node_id("a", "b", "c", "d");
    assert_eq!(id.len(), 64);
    assert!(
        id.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
}
