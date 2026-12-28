//! Modules that a module needs. Go may read the cache of the person who runs Molly, and nothing
//! else of that person.

use super::*;

const CHILD: &str = "MOLLY_GO_MODULES_TEST_CHILD";
const USES: &str = "package calc\n\nimport \"example.com/sum\"\n\nfunc Add(a, b int) int {\n\treturn sum.Of(a, b)\n}\n";
const REQUIRES: &str = "module example.com/calc\n\ngo 1.21\n\nrequire example.com/sum v1.0.0\n";

/// A `vendor/` of the repository works without a cache, and `go.work` at the root is used.
#[test]
fn a_vendored_module_and_a_workspace_are_built() {
    let vendored = [
        ("go.mod", REQUIRES),
        (
            "vendor/modules.txt",
            "# example.com/sum v1.0.0\n## explicit; go 1.21\nexample.com/sum\n",
        ),
        (
            "vendor/example.com/sum/sum.go",
            "package sum\n\nfunc Of(a, b int) int { return a + b }\n",
        ),
        (
            "calc/uses.go",
            "package calc\n\nimport _ \"example.com/sum\"\n",
        ),
    ];
    let workspace = [
        ("go.work", "go 1.21\n\nuse (\n\t.\n\t./sum\n)\n"),
        ("sum/go.mod", "module example.com/sum\n\ngo 1.21\n"),
        (
            "sum/sum.go",
            "package sum\n\nfunc Of(a, b int) int { return a + b }\n",
        ),
    ];
    for (label, files) in [("go-vendor", &vendored[..]), ("go-workspace", &workspace)] {
        let Some(project) = Project::new(label, files, &["go test ./calc"]) else {
            return;
        };
        assert_eq!(
            project.says(USES),
            (Outcome::Pass, String::new()),
            "{label}"
        );
    }
}

/// Go needs a version of itself that this machine does not have. No candidate can change that.
#[test]
fn a_module_for_another_version_of_go_is_not_run() {
    let files = [("go.mod", "module example.com/calc\n\ngo 9.0\n")];
    let Some(project) = Project::new("go-version", &files, &[TEST]) else {
        return;
    };
    let (outcome, says) = project.says(RIGHT);
    assert_eq!(outcome, Outcome::NotRun, "{says}");
    assert!(
        says.starts_with(&format!("command_unavailable: {TEST} (")) && says.contains("go >= 9.0"),
        "{says}"
    );
}

/// The child test runs with a module cache of its own, once with the module in it and once empty.
#[test]
fn a_module_comes_from_the_cache_alone() {
    if Command::new("go").arg("version").output().is_err() {
        eprintln!("skipped: go is not on this machine");
        return;
    }
    let root = scratch_dir("go-cache");
    let proxy = root.join("proxy/example.com/sum/@v");
    let text = "module example.com/sum\n\ngo 1.21\n";
    let files = root.join("zip");
    let module = "example.com/sum@v1.0.0";
    write(
        &files,
        &[
            (&format!("{module}/go.mod"), text),
            (
                &format!("{module}/sum.go"),
                "package sum\n\nfunc Of(a, b int) int { return a + b }\n",
            ),
        ],
    );
    write(
        &proxy,
        &[
            ("v1.0.0.info", "{\"Version\":\"v1.0.0\"}"),
            ("v1.0.0.mod", text),
            ("list", "v1.0.0\n"),
        ],
    );
    let zipped = Command::new("zip")
        .args(["-q", "-r", "-X", "-D"])
        .arg(proxy.join("v1.0.0.zip"))
        .arg("example.com")
        .current_dir(&files)
        .status();
    if !zipped.is_ok_and(|status| status.success()) {
        eprintln!("skipped: zip is not on this machine");
        let _ = std::fs::remove_dir_all(&root);
        return;
    }
    let user = root.join("user");
    write(
        &user,
        &[
            ("go.mod", REQUIRES),
            ("a.go", "package a\n\nimport _ \"example.com/sum\"\n"),
        ],
    );
    let (full, empty) = (root.join("full"), root.join("empty"));
    std::fs::create_dir_all(&empty).expect("an empty cache");
    let tidy = Command::new("go")
        .args(["mod", "tidy"])
        .current_dir(&user)
        .env("GOMODCACHE", &full)
        .env(
            "GOPROXY",
            format!("file://{}", root.join("proxy").display()),
        )
        .env("GOFLAGS", "-modcacherw")
        .env("GOENV", "off")
        .env("GOSUMDB", "off")
        .env("GOWORK", "off")
        .output()
        .expect("go mod tidy");
    assert!(tidy.status.success(), "{tidy:?}");
    write(
        &full,
        &[(
            "cache/vcs/clone/config",
            "url = https://name:word@example.com/x\n",
        )],
    );
    let sums = std::fs::read_to_string(user.join("go.sum")).expect("go.sum");
    for (cache, expected) in [(&full, "PASS"), (&empty, "NOT_RUN")] {
        let output = Command::new(std::env::current_exe().expect("this test program"))
            .args(["--exact", "modules::child", "--ignored", "--nocapture"])
            .env(CHILD, &sums)
            .env("GOMODCACHE", cache)
            .output()
            .expect("the child");
        let shown = String::from_utf8_lossy(&output.stdout);
        assert!(
            shown.contains(&format!("VERDICT:{expected}:")),
            "{shown} {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// The protected test tries to read the clones in the cache too: that has to fail in the sandbox.
#[test]
#[ignore = "runs only as the child of another test in this file, which sets its environment"]
fn child() {
    let Ok(sums) = std::env::var(CHILD) else {
        return;
    };
    let clones = PathBuf::from(std::env::var_os("GOMODCACHE").expect("a cache"))
        .join("cache/vcs/clone/config");
    let reads = format!(
        "package calc\n\nimport (\n\t\"os\"\n\t\"testing\"\n)\n\nfunc TestClones(t *testing.T) {{\n\tif _, err := os.ReadFile({clones:?}); err == nil {{\n\t\tt.Fatal(\"the clones can be read\")\n\t}}\n}}\n"
    );
    let mut files = vec![("go.mod", REQUIRES), ("go.sum", &*sums)];
    files.push((
        "calc/uses.go",
        "package calc\n\nimport _ \"example.com/sum\"\n",
    ));
    if cfg!(target_os = "macos") {
        files.push(("calc/clones_test.go", &reads));
    }
    let project = Project::new("go-child", &files, &["go vet ./...", TEST]).expect("go");
    let (outcome, says) = project.says(USES);
    println!("\nVERDICT:{}:{says}", outcome.as_str());
}
