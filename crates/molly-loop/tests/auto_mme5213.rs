use std::fs;

fn read(path: &str) -> String {
    let full = format!("{}/../../{}", env!("CARGO_MANIFEST_DIR"), path);
    fs::read_to_string(full).expect("read file")
}

fn contains_ci(haystack: &str, needle: &str) -> bool {
    haystack.to_lowercase().contains(&needle.to_lowercase())
}

#[test]
fn molly_maintains_local_markdown_journal_and_glossary() {
    let readme = read("README.md");
    assert!(
        contains_ci(&readme, ".molly/JOURNAL.md"),
        "README must document the local Markdown journal"
    );
    assert!(
        contains_ci(&readme, ".molly/GLOSSARY.md"),
        "README must document the living glossary"
    );
    assert!(
        contains_ci(&readme, "journal.track_in_git"),
        "README must document the opt-in git tracking flag"
    );

    let step = read("crates/molly-loop/src/step.rs");
    assert!(
        contains_ci(&step, "journal"),
        "step.rs must mention journal maintenance"
    );
    assert!(
        contains_ci(&step, "glossary"),
        "step.rs must mention glossary maintenance"
    );
}
