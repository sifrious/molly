//! A task that names a commit and runs a program of Composer. The packages come from the folder of
//! the repository when they are the ones that `composer.lock` of the commit names.

mod support;

use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use molly_verify::git;
use serde_json::{Value, json};
use support::commits::{ask, commit, edit_task, files, left_in_temp, of_a_commit};
use support::{FIXED, FakeOllama, Reply, Run, fake_ollama, kill_9, wait_until};

const INSTALLED: &str = "vendor/composer/installed.json";

/// The line in `uncertainty` that says what nobody compared.
const FROM_FOLDER: &str = "packages: vendor/ is not from source_revision. It was copied from the folder of repo, where each package has the version and reference that composer.lock of source_revision names. Nobody compared the files in it.";

fn write(repo: &Path, path: &str, text: &str) {
    let path = repo.join(path);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
    std::fs::write(path, text).expect("write");
}

/// A list of packages as Composer writes it, with one package in this version.
fn list(version: &str) -> String {
    json!({"packages": [{"name": "acme/tool", "version": version}]}).to_string()
}

/// A run of a task with a commit, `cargo test` and Pint. Pint is a small script that needs its
/// package. The folder has a space in its name, and after the commit the person went on to
/// another branch with another lock.
fn with_packages(label: &'static str, model: &FakeOllama) -> (Run, PathBuf, String) {
    let (run, calc, _) = of_a_commit(label, model);
    let repo = calc.with_file_name("my calc");
    std::fs::rename(&calc, &repo).expect("rename");
    git(&repo, &["checkout", "-q", "--", "src/lib.rs"]).expect("checkout");
    write(&repo, ".gitignore", "/vendor/\n");
    write(&repo, "composer.lock", &list("1.2.0"));
    let id = commit(&repo);

    git(&repo, &["checkout", "-q", "-b", "other"]).expect("branch");
    write(&repo, "composer.lock", &list("9.9.9"));
    commit(&repo);
    write(&repo, "src/lib.rs", "// not committed yet\n");

    write(&repo, INSTALLED, &list("1.2.0"));
    write(&repo, "vendor/acme/tool/tool.txt", "tool");
    let pint = "#!/bin/sh\nexec grep -q tool vendor/acme/tool/tool.txt\n";
    write(&repo, "vendor/bin/pint", pint);
    let program = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(repo.join("vendor/bin/pint"), program).expect("mode");

    edit_task(&run, |task| {
        task["repo"] = json!("my calc");
        task["revision"] = json!(id);
        let pint = json!({"cmd": ["vendor/bin/pint", "--test"], "timeout_s": 60, "kind": "gate"});
        let commands = task["verification"].as_array_mut();
        commands.expect("commands").push(pint);
    });
    (run, repo, id)
}

/// The verdict in the evidence of a run.
fn verdict(run: &Run) -> Value {
    let path = run.root.join("evidence").join(run.run_id);
    let text = std::fs::read(path.join("verdict.json")).expect("verdict.json");
    serde_json::from_slice(&text).expect("json")
}

#[test]
fn a_run_takes_the_packages_from_the_folder_and_says_so() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let (run, repo, id) = with_packages("packages", &model);
    write(&repo, "vendor/acme/tool/.env", "KEY=1\n");
    write(&repo, "vendor/acme/tool/.git/HEAD", "nobody needs it\n");
    symlink("../../src", repo.join("vendor/acme/linked")).expect("link");
    let before = files(&repo);

    let output = run.command().output().expect("molly-core runs");

    assert!(files(&repo) == before, "the run wrote into the repository");
    let said = support::after_notice(&String::from_utf8_lossy(&output.stderr));
    assert_eq!(output.status.code(), Some(0), "{said}");
    assert_eq!(
        said,
        "repo.warn: left out vendor/acme/linked, vendor/acme/tool/.env. A run works without the .env files of its repository, so that no value in them reaches the model or the evidence, and without the links in its vendor/. A check that needs one of them fails.\n"
    );
    let verdict = verdict(&run);
    assert_eq!(verdict["outcome"], "PASS", "{verdict}");
    assert_eq!(verdict["source_revision"], json!(id));
    let uncertainty = verdict["uncertainty"].as_array().expect("a list");
    assert_eq!(uncertainty.last(), Some(&json!(FROM_FOLDER)));
    assert_eq!(left_in_temp(&run), Vec::<PathBuf>::new());

    let trusted = run.state().join("work/trusted-e1");
    let tree = format!("{id}^{{tree}}");
    assert_eq!(
        ask(&trusted, &["rev-parse", "HEAD^{tree}"]),
        ask(&repo, &["rev-parse", &tree]),
        "the packages are no part of the base"
    );
    let journal = format!("{:?}", run.journal());
    assert!(!journal.contains("not from source_revision"));
    let _ = std::fs::remove_dir_all(&run.root);
}

/// Then `source_revision` says it all, and the folder is not asked.
#[test]
fn a_commit_with_its_own_packages_needs_none_of_the_folder() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let (run, repo, _) = with_packages("packages-own", &model);
    // The packages of the commit are the ones that its own lock names (MME-9774).
    write(&repo, "composer.lock", &list("1.2.0"));
    git(&repo, &["add", "--force", "vendor"]).expect("add");
    git(&repo, &["checkout", "-q", "--", "src/lib.rs"]).expect("checkout");
    let id = commit(&repo);
    std::fs::remove_dir_all(repo.join("vendor")).expect("remove");
    edit_task(&run, |task| task["revision"] = json!(id));
    let (code, summary) = run.once();
    assert_eq!(
        (code, summary["verdict"].as_str()),
        (0, Some("PASS")),
        "{summary}"
    );
    assert!(!verdict(&run).to_string().contains("packages: "));
    let _ = std::fs::remove_dir_all(&run.root);
}

/// The packages are about the machine and not about the candidate, so the run ends with `NOT_RUN`
/// and the code of the problem, before the model is asked (MME-9774). Nothing is copied.
#[test]
fn wrong_packages_are_not_run_before_the_model_is_asked() {
    type Edit = fn(&Run, &Path);
    let cases: [(&str, &str, &str, Edit); 4] = [
        (
            "other packages",
            "composer_lock_mismatch",
            "vendor/ does not have the packages that composer.lock of this commit names: acme/tool is 1.3.0 and not 1.2.0. Check out this commit, ",
            |_, repo| write(repo, INSTALLED, &list("1.3.0")),
        ),
        (
            "a link",
            "vendor_unavailable",
            "vendor/ is a link. ",
            |_, repo| {
                let (vendor, beside) = (repo.join("vendor"), repo.with_file_name("beside"));
                std::fs::rename(&vendor, &beside).expect("rename");
                symlink(beside, vendor).expect("link");
            },
        ),
        (
            "a bare repository",
            "vendor_unavailable",
            "vendor/composer/installed.json cannot be read: No such file or directory (os error 2). Check out this commit, ",
            |_, repo| {
                let whole = repo.with_file_name("whole");
                std::fs::rename(repo, &whole).expect("rename");
                let (from, to) = (whole.display().to_string(), repo.display().to_string());
                git(&whole, &["clone", "-q", "--bare", &from, &to]).expect("clone");
            },
        ),
        (
            "no lock",
            "composer_lock_missing",
            "this commit has no composer.lock, so it does not say which packages it needs. Leave out revision, ",
            |run, repo| {
                git(repo, &["rm", "-q", "--force", "composer.lock"]).expect("rm");
                let id = commit(repo);
                edit_task(run, |task| task["revision"] = json!(id));
            },
        ),
    ];
    for (label, problem, expected, edit) in cases {
        let model = fake_ollama(vec![Reply::Answer(FIXED)]);
        let (run, repo, _) = with_packages("packages-refused", &model);
        edit(&run, &repo);
        let before = files(&repo);
        let (code, summary) = run.once();
        assert_eq!(
            (code, summary["verdict"].as_str(), &summary["preflight"]),
            (3, Some("NOT_RUN"), &json!([problem])),
            "{label}: {summary}"
        );
        assert_eq!(summary["model_requests"], 0, "{label}");
        let blocker = verdict(&run)["blockers"][0].to_string();
        let named =
            format!("{problem}: repo my calc: verification runs vendor/bin/pint, and {expected}");
        assert!(blocker.contains(&named), "{label}: {blocker}");
        assert_eq!((model.hits(), model.warmups()), (0, 0), "{label}");
        let copy = run.state().join("work/trusted-e1/vendor");
        assert!(!copy.exists(), "{label}: nothing was copied");
        assert!(files(&repo) == before, "{label}");
        assert_eq!(left_in_temp(&run), Vec::<PathBuf>::new(), "{label}");
        let _ = std::fs::remove_dir_all(&run.root);
    }
}

/// The copy takes a quarter of a second. Should it be complete before the run is dead, then the
/// journal names it, and the second process is right to use it.
#[test]
fn a_run_that_was_killed_while_it_copied_the_packages_copies_them_again() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let (run, repo, _) = with_packages("packages-killed", &model);
    for n in 0..1500 {
        write(&repo, &format!("vendor/acme/large/{n}.php"), "<?php\n");
    }
    let before = files(&repo);
    let mut child = run
        .command()
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn");
    let large = run.state().join("work/trusted-e1/vendor/acme/large");
    wait_until("the copy", || large.is_dir());
    kill_9(&mut child);

    run.expire_lease();
    let (code, summary) = run.once();
    assert_eq!(
        (code, summary["verdict"].as_str()),
        (0, Some("PASS")),
        "{summary}"
    );
    let entries = run.journal();
    let frozen = entries.iter().find(|entry| entry["phase"] == "base_frozen");
    let epoch = &frozen.expect("a base")["epoch"];
    let copy = run.state().join(format!("work/trusted-e{epoch}/vendor"));
    assert_eq!(
        files(&copy).into_values().collect::<Vec<_>>(),
        files(&repo.join("vendor"))
            .into_values()
            .collect::<Vec<_>>()
    );
    assert!(files(&repo) == before, "the run wrote into the repository");
    let _ = std::fs::remove_dir_all(&run.root);
}
