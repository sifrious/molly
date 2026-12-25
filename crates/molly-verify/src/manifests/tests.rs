use super::*;
use serde_json::{Value, json};

/// A package in `/repo/<name>` with this kind of target, whose code begins in `code.rs`. `uses` has
/// the kind and the place of each dependency.
fn package(name: &str, kind: &str, uses: &[(Option<&str>, &str)]) -> Value {
    let dependencies: Vec<Value> = uses
        .iter()
        .map(|(kind, path)| json!({"name": "x", "kind": kind, "path": path}))
        .collect();
    json!({
        "name": name,
        "manifest_path": format!("/repo/{name}/Cargo.toml"),
        "dependencies": dependencies,
        "targets": [
            {"kind": ["test"], "src_path": format!("/repo/{name}/tests/a.rs")},
            {"kind": [kind], "src_path": format!("/repo/{name}/code.rs")},
        ],
    })
}

fn manifests(packages: &[Value]) -> Manifests {
    let text = json!({"packages": packages, "workspace_root": "/repo", "version": 1});
    serde_json::from_value(text).expect("the answer of Cargo")
}

fn early(packages: &[Value]) -> Vec<String> {
    let early = manifests(packages).early();
    early
        .iter()
        .map(|path| path.display().to_string())
        .collect()
}

#[test]
fn the_code_of_most_packages_runs_after_cargo_compiled_it() {
    assert_eq!(early(&[]), Vec::<String>::new());
    let packages = [
        package(
            "app",
            "lib",
            &[(None, "/repo/help"), (Some("dev"), "/repo/cases")],
        ),
        package("help", "lib", &[]),
        package("cases", "bin", &[]),
    ];
    assert_eq!(early(&packages), Vec::<String>::new());
}

#[test]
fn a_procedural_macro_runs_early_with_what_it_uses() {
    let packages = [
        package("deep", "lib", &[]),
        package("help", "lib", &[(None, "/repo/deep")]),
        package(
            "mac",
            "proc-macro",
            &[(None, "/repo/help"), (Some("dev"), "/repo/app")],
        ),
        package("app", "lib", &[(None, "/repo/mac")]),
    ];
    assert_eq!(early(&packages), ["/repo/deep", "/repo/help", "/repo/mac"]);
}

/// A build script can have another name than `build.rs`. Only its own file is early, not the package
/// around it.
#[test]
fn a_build_script_runs_early_with_what_it_uses() {
    let packages = [
        package(
            "app",
            "custom-build",
            &[(Some("build"), "/repo/make"), (None, "/repo/other")],
        ),
        package("make", "lib", &[(None, "/repo/deep")]),
        package("other", "lib", &[]),
        package("deep", "lib", &[(None, "/repo/make")]),
    ];
    assert_eq!(
        early(&packages),
        ["/repo/app/code.rs", "/repo/deep", "/repo/make"]
    );
}

/// A dependency from a registry has no path.
#[test]
fn a_package_that_is_not_in_the_repository_does_not_matter() {
    let mut app = package("app", "lib", &[]);
    app["dependencies"] =
        json!([{"name": "cc", "kind": "build", "path": null}, {"name": "cc", "kind": "build"}]);
    assert_eq!(early(&[app]), Vec::<String>::new());
}

#[test]
fn an_answer_without_one_of_the_parts_cannot_be_read() {
    let whole = json!({"packages": [package("app", "lib", &[])], "workspace_root": "/repo"});
    assert!(serde_json::from_value::<Manifests>(whole.clone()).is_ok());
    for part in [
        "/packages",
        "/workspace_root",
        "/packages/0/manifest_path",
        "/packages/0/dependencies",
        "/packages/0/targets",
        "/packages/0/targets/0/kind",
        "/packages/0/targets/0/src_path",
    ] {
        let mut answer = whole.clone();
        *answer.pointer_mut(part).expect("a part") = Value::Null;
        assert!(
            serde_json::from_value::<Manifests>(answer).is_err(),
            "{part}"
        );
    }
}

/// The answer about a repository in `/repo` with the packages `app`, `mac` and `own`.
fn root(workspace: &str, files: &[&str]) -> Result<PathBuf, String> {
    let mut manifests = manifests(&[
        package("app", "lib", &[]),
        package("mac", "proc-macro", &[]),
        package("own", "custom-build", &[]),
    ]);
    manifests.workspace_root = PathBuf::from(workspace);
    let files: Vec<String> = files.iter().map(|file| (*file).to_owned()).collect();
    manifests.root(Path::new("/repo"), &files)
}

#[test]
fn the_workspace_of_cargo_has_a_place_in_the_repository() {
    let files = [
        "app/src/lib.rs",
        "machine/src/lib.rs",
        "src/mac/lib.rs",
        "own/src/lib.rs",
    ];
    assert_eq!(root("/repo", &files), Ok(PathBuf::new()));
    assert_eq!(root("/repo/rust/calc", &[]), Ok(PathBuf::from("rust/calc")));
    let outside = "the workspace of Cargo is not in the repository";
    for workspace in ["/repo-2", "/", "repo"] {
        assert_eq!(root(workspace, &files), Err(outside.to_owned()));
    }
}

#[test]
fn a_task_that_may_change_early_code_has_no_list_that_counts() {
    for file in ["mac/src/lib.rs", "mac/templates/a.txt", "own/code.rs"] {
        let says =
            format!("{file} runs while Cargo compiles, so it can change the list of test programs");
        assert_eq!(root("/repo", &["app/src/lib.rs", file]), Err(says));
    }
}
