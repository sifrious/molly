// Generated from the PHP classes at 22adb2ab0db0 by the molly-queue catalog builder.
// Expected values are PHP outputs; do not edit them by hand.

use molly_knowledge::graph_cache::{cache_path, cache_root};
use molly_settings::HomeEnv;

// The explicit root, MOLLY_HOME, HOME, USERPROFILE, the temporary directory, and the wanted root.
type RootCase = (
    Option<&'static str>,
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
        None,
        "/tmp",
        "/explicit",
    ),
    (
        Some("/explicit/"),
        None,
        Some("/home/u"),
        None,
        "/tmp",
        "/explicit/",
    ),
    (
        None,
        Some("/mh"),
        Some("/home/u"),
        None,
        "/tmp",
        "/mh/graph-cache",
    ),
    (
        None,
        Some("/mh/"),
        Some("/home/u"),
        None,
        "/tmp",
        "/mh/graph-cache",
    ),
    (
        None,
        Some(""),
        Some("/home/u"),
        None,
        "/tmp",
        "/home/u/.molly/graph-cache",
    ),
    (
        None,
        None,
        Some("/home/u"),
        None,
        "/tmp",
        "/home/u/.molly/graph-cache",
    ),
    (
        None,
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
        None,
        "/tmp",
        "C:/mh/graph-cache",
    ),
    (Some("C:\\r"), None, None, None, "/tmp", "C:\\r"),
    (
        None,
        None,
        Some("/home/u"),
        Some("/profile/u"),
        "/tmp",
        "/home/u/.molly/graph-cache",
    ),
    (
        None,
        None,
        None,
        Some("C:\\Users\\u\\"),
        "/tmp",
        "C:/Users/u/.molly/graph-cache",
    ),
    (
        None,
        None,
        Some(""),
        Some("/profile/u"),
        "/tmp",
        "/profile/u/.molly/graph-cache",
    ),
    (
        None,
        None,
        Some("0"),
        Some("/profile/u"),
        "/tmp",
        "/profile/u/.molly/graph-cache",
    ),
    (
        None,
        None,
        None,
        Some(""),
        "/tmp",
        "/tmp/.molly/graph-cache",
    ),
    (
        None,
        None,
        None,
        Some("0"),
        "/tmp",
        "/tmp/.molly/graph-cache",
    ),
    (
        None,
        Some("/mh"),
        None,
        Some("/profile/u"),
        "/tmp",
        "/mh/graph-cache",
    ),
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
    for (explicit, molly_home, home, userprofile, temp_dir, want) in ROOTS {
        let env = HomeEnv {
            molly_home: *molly_home,
            home: *home,
            userprofile: *userprofile,
            temp_dir,
        };
        assert_eq!(cache_root(*explicit, &env), *want, "{explicit:?} {env:?}");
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
