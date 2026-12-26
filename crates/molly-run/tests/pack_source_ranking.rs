use molly_run::{Task, retrieve};

fn make_task(symbols: &[&str]) -> Task {
    serde_json::from_value(serde_json::json!({
        "id": "pack-ranking-fixture",
        "title": "Rank symbol-matching test files by distinct symbol hit count",
        "description": "Select the highest-relevance test files first under a bounded token budget.",
        "repo": "repo",
        "symbols": symbols,
        "acceptance": ["cargo test passes"],
        "authorized_files": ["src/lib.rs"],
        "protected": ["tests/protected.rs", "Cargo.toml", "Cargo.lock"],
        "verification": [{"cmd": ["cargo", "test", "--offline"], "timeout_s": 60}]
    }))
    .expect("valid task")
}

fn padded(body: &str, target_len: usize) -> String {
    let mut s = body.to_owned();
    while s.len() < target_len {
        s.push_str(
            "// padding line for deterministic token budget accounting
",
        );
    }
    s
}

#[test]
fn ranks_non_protected_tests_by_distinct_symbol_hits_under_budget() {
    let root = std::env::temp_dir().join(format!("molly-pack-rank-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).expect("src dir");
    std::fs::create_dir_all(root.join("tests")).expect("tests dir");

    std::fs::write(
        root.join("src/lib.rs"),
        "pub fn entry() {}
",
    )
    .expect("write lib");
    std::fs::write(
        root.join("tests/protected.rs"),
        "#[test] fn p() {}
",
    )
    .expect("write prot");
    std::fs::write(
        root.join("tests/a_one_hit.rs"),
        padded(
            "// Alpha Alpha Alpha
",
            400,
        ),
    )
    .expect("write a");
    std::fs::write(
        root.join("tests/m_two_hits.rs"),
        padded(
            "// Beta and Alpha
",
            400,
        ),
    )
    .expect("write m");
    std::fs::write(
        root.join("tests/z_three_hits.rs"),
        padded(
            "// Gamma, Alpha, Beta
",
            400,
        ),
    )
    .expect("write z");

    let base = vec![
        "src/lib.rs".to_owned(),
        "tests/a_one_hit.rs".to_owned(),
        "tests/m_two_hits.rs".to_owned(),
        "tests/protected.rs".to_owned(),
        "tests/z_three_hits.rs".to_owned(),
    ];
    let task = make_task(&["Alpha", "Beta", "Gamma"]);

    // Budget fits src/lib.rs (~5 tok) + tests/protected.rs (~5 tok) + two ~110-tok test files,
    // forcing the lowest-ranked test file (a_one_hit.rs) to be dropped.
    let (pack, dropped) = retrieve(&root, &root, &base, &task, 250);
    let paths: Vec<&str> = pack.iter().map(|item| item.path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            "src/lib.rs",
            "tests/protected.rs",
            "tests/z_three_hits.rs",
            "tests/m_two_hits.rs",
        ],
        "expected highest-symbol-hit test files to be selected first"
    );

    assert_eq!(
        pack[2].reason,
        "file below tests/ that mentions `Alpha`, `Beta`, `Gamma`"
    );
    assert_eq!(
        pack[3].reason,
        "file below tests/ that mentions `Alpha`, `Beta`"
    );

    assert!(
        dropped.iter().any(|entry| {
            entry["path"] == "tests/a_one_hit.rs" && entry["reason"] == "over max_context_tokens"
        }),
        "expected tests/a_one_hit.rs to be dropped over budget, got: {dropped:?}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn breaks_ties_deterministically_by_path_and_preserves_single_symbol_citation() {
    let root = std::env::temp_dir().join(format!("molly-pack-tie-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).expect("src dir");
    std::fs::create_dir_all(root.join("tests")).expect("tests dir");

    std::fs::write(
        root.join("src/lib.rs"),
        "pub fn entry() {}
",
    )
    .expect("write lib");
    std::fs::write(
        root.join("tests/protected.rs"),
        "#[test] fn p() {}
",
    )
    .expect("write prot");
    std::fs::write(
        root.join("tests/a_tie.rs"),
        "// Alpha Beta
",
    )
    .expect("write a");
    std::fs::write(
        root.join("tests/b_tie.rs"),
        "// Beta Alpha
",
    )
    .expect("write b");
    std::fs::write(
        root.join("tests/c_single.rs"),
        "// Gamma
",
    )
    .expect("write c");

    let base = vec![
        "src/lib.rs".to_owned(),
        "tests/a_tie.rs".to_owned(),
        "tests/b_tie.rs".to_owned(),
        "tests/c_single.rs".to_owned(),
        "tests/protected.rs".to_owned(),
    ];
    let task = make_task(&["Alpha", "Beta", "Gamma"]);

    let (pack, dropped) = retrieve(&root, &root, &base, &task, 4096);
    assert!(dropped.is_empty());
    let paths: Vec<&str> = pack.iter().map(|item| item.path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            "src/lib.rs",
            "tests/protected.rs",
            "tests/a_tie.rs",
            "tests/b_tie.rs",
            "tests/c_single.rs",
        ]
    );
    assert_eq!(pack[4].reason, "file below tests/ that mentions `Gamma`");

    let _ = std::fs::remove_dir_all(&root);
}
