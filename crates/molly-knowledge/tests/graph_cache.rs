// Generated from the PHP classes at 22adb2ab0db0 by the molly-queue catalog builder.
// Expected values are PHP outputs; do not edit them by hand.

use molly_knowledge::graph_cache::{cache_path, cache_root};

type RootCase = (
    Option<&'static str>,
    Option<&'static str>,
    Option<&'static str>,
    &'static str,
    &'static str,
);
const ROOTS: &[RootCase] = &[
    (
        Some("/explicit"),
        Some("/mh"),
        Some("/home/u"),
        "/tmp",
        "/explicit",
    ),
    (
        Some("/explicit/"),
        None,
        Some("/home/u"),
        "/tmp",
        "/explicit/",
    ),
    (
        None,
        Some("/mh"),
        Some("/home/u"),
        "/tmp",
        "/mh/graph-cache",
    ),
    (
        None,
        Some("/mh/"),
        Some("/home/u"),
        "/tmp",
        "/mh/graph-cache",
    ),
    (
        None,
        Some(""),
        Some("/home/u"),
        "/tmp",
        "/home/u/.molly/graph-cache",
    ),
    (
        None,
        None,
        Some("/home/u"),
        "/tmp",
        "/home/u/.molly/graph-cache",
    ),
    (
        None,
        None,
        None,
        "/var/folders/1b/dk3hzjb529v0y2n_cm_6lp180000gn/T",
        "/var/folders/1b/dk3hzjb529v0y2n_cm_6lp180000gn/T/.molly/graph-cache",
    ),
    (
        None,
        Some("C:\\mh\\"),
        Some("/home/u"),
        "/tmp",
        "C:/mh/graph-cache",
    ),
    (Some("C:\\r"), None, None, "/tmp", "C:\\r"),
];

const PATHS: &[(&str, &str, &str, &str)] = &[
    (
        "laravel",
        "laravel/framework",
        "v11.9.2",
        "/r/laravel/laravel__framework/v11.9.2/snapshot.json",
    ),
    (
        "nativephp",
        "nativephp/desktop",
        "2.0.0",
        "/r/nativephp/nativephp__desktop/2.0.0/snapshot.json",
    ),
    ("x", "a/b/c", "1", "/r/x/a__b__c/1/snapshot.json"),
    ("", "", "", "/r////snapshot.json"),
    ("ns", "pkg", "v/1", "/r/ns/pkg/v/1/snapshot.json"),
];

#[test]
fn root_matches_php() {
    for (explicit, molly_home, home, tmp, want) in ROOTS {
        assert_eq!(
            cache_root(*explicit, *molly_home, *home, tmp),
            *want,
            "{explicit:?} {molly_home:?} {home:?}"
        );
    }
}

#[test]
fn path_matches_php() {
    for (ns, pkg, ver, want) in PATHS {
        assert_eq!(
            cache_path("/r", ns, pkg, ver),
            *want,
            "{ns:?} {pkg:?} {ver:?}"
        );
    }
}
