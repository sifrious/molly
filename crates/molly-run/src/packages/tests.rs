//! Whether `vendor/` has the packages that a commit names.

use serde_json::{Value, json};

use super::*;

mod copy;

/// A package as Composer writes it, with a reference when it has one.
fn package(name: &str, version: &str, reference: Option<&str>) -> Value {
    json!({
        "name": name,
        "version": version,
        "source": {"type": "git", "url": "https://localhost/x.git", "reference": reference},
        "dist": {"type": "zip", "url": "https://localhost/x.zip", "reference": reference, "shasum": ""},
        "require": {"php": "^8.4"},
        "type": "library",
    })
}

/// The text of a `composer.lock`.
fn lock(packages: &[Value], dev: &[Value]) -> Vec<u8> {
    json!({
        "_readme": ["This file locks the dependencies"], "content-hash": "0123",
        "packages": packages, "packages-dev": dev, "aliases": [], "minimum-stability": "stable",
    })
    .to_string()
    .into_bytes()
}

/// The text of a `vendor/composer/installed.json`. It has one list for both kinds of packages.
fn installed(packages: &[Value]) -> Vec<u8> {
    json!({"packages": packages, "dev": true, "dev-package-names": ["acme/test"]})
        .to_string()
        .into_bytes()
}

/// What differs between a lock with these packages and an `installed.json` with those.
fn differs(locked: &[Value], there: &[Value]) -> Option<String> {
    let (locked, there) = (lock(locked, &[]), installed(there));
    difference(
        &listed(&locked).expect("a lock"),
        &listed(&there).expect("a list"),
    )
}

#[test]
fn the_packages_of_both_lists_of_a_lock_are_the_installed_ones() {
    let tool = package("acme/tool", "1.2.0", Some("aa11"));
    let test = package("acme/test", "v3.0.1", Some("bb22"));
    let wanted = lock(std::slice::from_ref(&tool), std::slice::from_ref(&test));
    let there = installed(&[test.clone(), tool.clone()]);
    let (wanted, there) = (
        listed(&wanted).expect("lock"),
        listed(&there).expect("list"),
    );
    assert_eq!(wanted.len(), 2);
    assert_eq!(difference(&wanted, &there), None);

    let without_dev = listed(&installed(&[tool])).expect("a list");
    assert_eq!(
        difference(&wanted, &without_dev).as_deref(),
        Some("acme/test v3.0.1 is missing")
    );
}

#[test]
fn a_lock_without_packages_wants_none() {
    assert_eq!(differs(&[], &[]), None);
    let only_packages = listed(br#"{"packages": []}"#).expect("a list");
    assert!(only_packages.is_empty());
}

#[test]
fn each_difference_is_one_sentence_about_one_package() {
    let one = |version, reference| [package("acme/tool", version, reference)];
    for (wanted, there, said) in [
        (
            &one("1.2.0", Some("aa11"))[..],
            &one("1.3.0", Some("cc33"))[..],
            "acme/tool is 1.3.0 and not 1.2.0",
        ),
        (
            &one("dev-main", Some("aa11")),
            &one("dev-main", Some("cc33")),
            "acme/tool dev-main is at cc33 and not at aa11",
        ),
        (
            &one("dev-main", Some("aa11")),
            &one("dev-main", None),
            "acme/tool dev-main is at an unknown reference and not at aa11",
        ),
        (
            &one("dev-main", None),
            &one("dev-main", Some("cc33")),
            "acme/tool dev-main is at cc33 and not at an unknown reference",
        ),
        (
            &one("1.2.0", Some("aa11")),
            &[],
            "acme/tool 1.2.0 is missing",
        ),
        (
            &[],
            &one("1.2.0", Some("aa11")),
            "acme/tool 1.2.0 is too much",
        ),
        // Composer writes a version as the package has it.
        (
            &one("v1.2.0", None),
            &one("1.2.0", None),
            "acme/tool is 1.2.0 and not v1.2.0",
        ),
    ] {
        assert_eq!(differs(wanted, there).as_deref(), Some(said));
    }
    assert_eq!(differs(&one("1.2.0", None), &one("1.2.0", None)), None);
}

/// Composer can install a package from its source or from an archive, and a package can have only
/// one of the two. Both name the same commit of the package.
#[test]
fn the_reference_is_the_one_of_the_archive_or_else_of_the_source() {
    let of = |kinds: &[(&str, Value)]| {
        let mut package = json!({"name": "acme/tool", "version": "dev-main"});
        for (kind, reference) in kinds {
            package[kind] = json!({"type": "x", "reference": reference});
        }
        package
    };
    let both = of(&[("dist", json!("aa11")), ("source", json!("bb22"))]);
    for (same, text) in [
        (of(&[("dist", json!("aa11"))]), "an archive only"),
        (of(&[("source", json!("aa11"))]), "a source only"),
        (
            of(&[("dist", Value::Null), ("source", json!("aa11"))]),
            "an archive without a reference",
        ),
    ] {
        assert_eq!(
            differs(std::slice::from_ref(&both), &[same]),
            None,
            "{text}"
        );
    }
    let mut other = both.clone();
    other["dist"]["reference"] = json!("bb22");
    assert_eq!(
        differs(&[both], &[other]).as_deref(),
        Some("acme/tool dev-main is at bb22 and not at aa11")
    );
}

#[test]
fn the_packages_come_in_the_order_of_their_names() {
    let wanted = [
        package("d/d", "1", Some("11")),
        package("b/b", "1", None),
        package("a/a", "1", None),
    ];
    let there = [
        package("c/c", "1", None),
        package("d/d", "1", Some("22")),
        package("b/b", "2", None),
    ];
    assert_eq!(
        differs(&wanted, &there).as_deref(),
        Some(
            "a/a 1 is missing, b/b is 2 and not 1, c/c 1 is too much, d/d 1 is at 22 and not at 11"
        )
    );
}

/// A `vendor/` of another time can differ in every package.
#[test]
fn ten_packages_are_named_and_the_others_are_counted() {
    for (count, more) in [(10, ""), (11, ", and 1 more"), (25, ", and 15 more")] {
        let wanted: Vec<Value> = (10..10 + count)
            .map(|n| package(&format!("acme/p{n}"), "1.0.0", None))
            .collect();
        let ten: Vec<String> = (10..20)
            .map(|n| format!("acme/p{n} 1.0.0 is missing"))
            .collect();
        assert_eq!(
            differs(&wanted, &[]),
            Some(format!("{}{more}", ten.join(", "))),
            "{count}"
        );
    }
}

/// The place is all that the text says. What JSON says itself can have a value of the file in it.
#[test]
fn a_text_that_is_no_list_of_packages_is_refused_with_the_place() {
    let whole = installed(&[package("acme/tool", "1.2.0", None)]);
    let cut = &whole[..whole.len() / 2];
    let column = cut.len();
    for (text, place) in [
        (&b""[..], "line 1, column 0".to_owned()),
        (b"\n  ", "line 2, column 2".to_owned()),
        (cut, format!("line 1, column {column}")),
        (b"not json", "line 1, column 2".to_owned()),
        (b"{}", "line 1, column 2".to_owned()),
        (
            br#"{"packages": "private"}"#,
            "line 1, column 22".to_owned(),
        ),
        (
            b"{\"packages\": [\n{\"version\": \"private\"}]}",
            "line 2, column 22".to_owned(),
        ),
        // Composer 1 wrote the list alone.
        (
            br#"[{"name": "acme/private", "version": "1"}]"#,
            "line 1, column 1".to_owned(),
        ),
        (b"{\"packages\": [\xff]}", "line 1, column 15".to_owned()),
    ] {
        assert_eq!(
            listed(text),
            Err(place),
            "{}",
            String::from_utf8_lossy(text)
        );
    }
}
