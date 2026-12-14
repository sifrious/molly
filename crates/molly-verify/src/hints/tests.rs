use super::*;

/// A line that begins with a macro call: the macro can make tests, and nobody reads it.
#[test]
fn a_macro_call_among_the_items_is_seen() {
    for source in [
        "cases!(a, b);\n",
        "fn a() {}\nthread_local! {\n}\n",
        "my::own::cases! { a }\n",
        "include!(\"cases.rs\");\n",
    ] {
        assert!(calls_a_macro(source), "{source}");
    }
    for source in [
        "",
        "    cases!(a, b);\n",
        "macro_rules! cases {\n}\n",
        "#![allow(dead_code)]\n",
        "let a = !b;\n",
        "//! cases!\n",
        "!\n",
        "fn a() { panic!() }\n",
    ] {
        assert!(!calls_a_macro(source), "{source}");
    }
}

#[test]
fn a_condition_other_than_test_is_seen() {
    for source in [
        "#[cfg(windows)]\nfn a() {}\n",
        "#![cfg(feature = \"slow\")]\n",
        "    #[cfg(not(unix))]\n",
        "#[cfg_attr(miri, ignore)]\n",
        "#[cfg(test)]\nmod tests {\n    #[cfg(windows)]\n",
    ] {
        assert!(has_a_condition(source), "{source}");
    }
    for source in [
        "",
        "#[cfg(test)]\nmod tests;\n",
        "#![cfg(test)]\n",
        "fn cfg() {}\n",
    ] {
        assert!(!has_a_condition(source), "{source}");
    }
}
