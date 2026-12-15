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
        "#[cfg(test)] #[cfg(feature = \"slow\")] mod more {\n",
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

#[test]
fn a_function_with_the_word_test_in_an_attribute_is_named() {
    for (source, names) in [
        ("#[test]\nfn a_b() {}\n", &["a_b"][..]),
        ("    #[test]\n    fn inner() {}\n", &["inner"]),
        ("#[test]\n#[should_panic]\npub fn c() {}\n", &["c"]),
        ("#[should_panic]\n#[test]\nfn c() {}\n", &["c"]),
        ("#[test]\npub(crate) fn c() {}\n", &["c"]),
        ("#[test]\n// slow\nfn c() {}\n", &["c"]),
        ("#[test]\n// fn old() {}\nfn c() {}\n", &["c"]),
        ("#[cfg(test)] #[test] fn c() {}\n", &["c"]),
        ("#[test] fn c() {} // slow\nfn helper() {}\n", &["c"]),
        ("#[test]\n/// slow\n\nfn c() {}\n", &["c"]),
        ("#[test] #[ignore] fn c() {}\n", &["c"]),
        ("#[test] fn c() {}\n#[test] fn d() {}\n", &["c", "d"]),
        ("#[tokio::test]\nasync fn waits() {}\n", &["waits"]),
        (
            "#[tokio::test(flavor = \"current_thread\")]\nasync fn waits() {}\n",
            &["waits"],
        ),
        ("#[test_case(1, 2)]\nfn adds(a: u8, b: u8) {}\n", &["adds"]),
        ("#[test]\nfn r#match() {}\n", &["r#match"]),
        ("#[test]\nfn \u{fc}ber() {}\n", &["\u{fc}ber"]),
        ("#[test]\nfn x<T>() {}\n", &["x"]),
        ("#[cfg(test)]\n#[test]\nfn x() {}\n", &["x"]),
        (
            "#[cfg_attr(feature = \"rt\", tokio::test)]\nasync fn waits() {}\n",
            &["waits"],
        ),
        (
            "#[tokio::test(\n    flavor = \"multi_thread\",\n)]\nasync fn waits() {}\n",
            &["waits"],
        ),
        (
            "#[rstest]\n#[case(\n    Some(1),\n)]\nfn adds(#[case] a: u8) {}\n",
            &["adds"],
        ),
    ] {
        assert_eq!(test_names(source), names, "{source}");
    }
}

#[test]
fn another_function_is_not_named() {
    for source in [
        "",
        "fn helper() {}\n",
        "#[cfg(test)]\nfn helper() {}\n",
        "#[cfg(test)]\nmod tests {\n    fn helper() {}\n}\n",
        "#[cfg(any(test, feature = \"testing\"))]\npub fn helper() {}\n",
        "#[inline]\nfn helper() {}\n",
        "#[test]\nconst A: u8 = 1;\nfn helper() {}\n",
        "#[test]\nmod a {\n    fn helper() {}\n}\n",
        "struct A {\n    #[serde(rename = \"latest\")]\n    last: u8,\n}\nfn helper() {}\n",
        "// #[test]\nfn helper() {}\n",
        "// #[test]\n// fn old() {}\n",
        "macro_rules! t { ($n:ident) => {\n    #[test]\n    fn $n() {}\n} }\n",
        "#[test]\n",
        "#[test",
    ] {
        assert_eq!(test_names(source), Vec::<String>::new(), "{source}");
    }
}
