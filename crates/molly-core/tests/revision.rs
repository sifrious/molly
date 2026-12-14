//! A task names a commit of a real repository. The run works on that commit and never writes to
//! the repository.

mod support;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use molly_verify::git;
use serde_json::{Value, json};
use support::files::with_own_files;
use support::{FIXED, FakeOllama, Reply, Run, fake_ollama, kill_9, wait_until};

/// Every file below a directory, with what is in it.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(dir).expect("directory").flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.insert(path.clone(), std::fs::read(path).expect("file"));
        }
    }
    found
}

/// Commit all files of a repository, and give the id of the commit.
fn commit(repo: &Path) -> String {
    let person = "-c user.name=p -c user.email=p@localhost commit -q -m work";
    for step in ["init -q", "add -A", person] {
        git(repo, &step.split(' ').collect::<Vec<_>>()).expect("git");
    }
    ask(repo, &["rev-parse", "HEAD"])
}

fn ask(repo: &Path, question: &[&str]) -> String {
    git(repo, question).expect("git").trim().to_owned()
}

/// Change the task file of a run that has its own files.
fn edit_task(run: &Run, edit: impl FnOnce(&mut Value)) {
    let text = std::fs::read(&run.task).expect("task.json");
    let mut task = serde_json::from_slice(&text).expect("json");
    edit(&mut task);
    std::fs::write(&run.task, task.to_string()).expect("task.json");
}

/// A run of a task that names a commit of the repository beside it, with that repository and the
/// commit. The person who works there has changed a file since. The temp directory is one that
/// only this run uses.
fn of_a_commit(label: &'static str, model: &FakeOllama) -> (Run, PathBuf, String) {
    let mut run = with_own_files(Run::new(label, &model.url));
    let repo = run.task.with_file_name("calc");
    let id = commit(&repo);
    std::fs::write(repo.join("src/lib.rs"), "// not committed yet\n").expect("write");
    edit_task(&run, |task| task["revision"] = json!(id));
    let temp = run.root.join("temp");
    std::fs::create_dir_all(&temp).expect("mkdir");
    run.env
        .push(("TMPDIR".to_owned(), temp.display().to_string()));
    (run, repo, id)
}

/// What is left in the temp directory of the run.
fn left_in_temp(run: &Run) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(run.root.join("temp")).expect("temp");
    entries.flatten().map(|entry| entry.path()).collect()
}

/// The run starts as it does in a hook of the repository, where Git names it in the environment.
#[test]
fn a_run_works_on_the_commit_and_leaves_the_repository_alone() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let (mut run, repo, id) = of_a_commit("commit", &model);
    let dir = repo.join(".git");
    for (name, path) in [
        ("GIT_DIR", dir.clone()),
        ("GIT_WORK_TREE", repo.clone()),
        ("GIT_INDEX_FILE", dir.join("index")),
    ] {
        run.env.push((name.to_owned(), path.display().to_string()));
    }
    let before = files(&repo);
    let (code, summary) = run.once();
    assert!(files(&repo) == before, "the run wrote into the repository");
    assert_eq!(
        (code, summary["verdict"].as_str()),
        (0, Some("PASS")),
        "{summary}"
    );
    assert_eq!(left_in_temp(&run), Vec::<PathBuf>::new());

    let trusted = run.state().join("work/trusted-e1");
    let tree = format!("{id}^{{tree}}");
    assert_eq!(
        ask(&trusted, &["rev-parse", "HEAD^{tree}"]),
        ask(&repo, &["rev-parse", &tree])
    );
    let prompts = model.prompts.lock().expect("prompts");
    assert!(!prompts.join("").contains("not committed yet"));

    let evidence = run.root.join("evidence/commit");
    let read = |file: &str| -> Value {
        let text = std::fs::read(evidence.join(file)).expect(file);
        serde_json::from_slice(&text).expect("json")
    };
    let verdict = read("verdict.json");
    assert_eq!(verdict["source_revision"], json!(id));
    assert_eq!(
        verdict["frozen_base"],
        json!(ask(&trusted, &["rev-parse", "HEAD"]))
    );
    assert_eq!(read("pack.json")["items"][1]["path"], "tests/arith.rs");
    let _ = std::fs::remove_dir_all(&run.root);
}

/// A check can need the `.env`, so a person hears about it. Nobody expects build output in a copy.
#[test]
fn a_run_says_once_that_it_leaves_out_the_dotenv_file_of_the_commit() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let (run, repo, _) = of_a_commit("commit-dotenv", &model);
    for file in [".env", "target/debug/output"] {
        let path = repo.join(file);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
        std::fs::write(path, "").expect(file);
        git(&repo, &["add", file]).expect("add");
    }
    let person = "-c user.name=p -c user.email=p@localhost commit -q -m more";
    git(&repo, &person.split(' ').collect::<Vec<_>>()).expect("commit");
    let id = ask(&repo, &["rev-parse", "HEAD"]);
    edit_task(&run, |task| task["revision"] = json!(id));

    let output = run.command().output().expect("molly-core runs");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "repo.warn: left out .env. A run works without the .env files of its repository, so that no value in them reaches the model or the evidence, and without the links in its vendor/. A check that needs one of them fails.\n"
    );
    let base = run.state().join("work/trusted-e1");
    assert!(!base.join(".env").exists() && !base.join("target").exists());
    let _ = std::fs::remove_dir_all(&run.root);
}

/// The first of them are wrong in the task file, so nothing starts. Only the repository can say
/// what is wrong with the others.
#[test]
fn a_commit_that_no_run_can_work_with_is_refused_before_the_model_is_asked() {
    type Edit = fn(&Run, &Path, &str);
    let cases: [(&str, bool, &str, Edit); 10] = [
        (
            "a branch",
            false,
            "revision is main. Give the full id of a commit",
            |run, _, _| {
                edit_task(run, |task| task["revision"] = json!("main"));
            },
        ),
        (
            "a short id",
            false,
            "Give the full id of a commit",
            |run, _, id| {
                edit_task(run, |task| task["revision"] = json!(id[..12]));
            },
        ),
        (
            "a program of Composer",
            false,
            "verification runs vendor/bin/pest",
            |run, _, _| {
                edit_task(run, |task| {
                    task["verification"][0]["cmd"] = json!(["vendor/bin/pest"])
                });
            },
        ),
        (
            "no such commit",
            true,
            "the base 1111111111111111111111111111111111111111 cannot be read",
            |run, _, _| {
                edit_task(run, |task| task["revision"] = json!("1".repeat(40)));
            },
        ),
        ("a tag", true, "is the id of a tag", |run, repo, _| {
            git(
                repo,
                &[
                    "-c",
                    "user.name=p",
                    "-c",
                    "user.email=p@localhost",
                    "tag",
                    "-a",
                    "-m",
                    "v",
                    "v1",
                ],
            )
            .expect("tag");
            let tag = ask(repo, &["rev-parse", "v1"]);
            edit_task(run, |task| task["revision"] = json!(tag));
        }),
        (
            "a directory of it",
            true,
            "this is the directory src/ of a repository",
            |run, _, _| {
                edit_task(run, |task| task["repo"] = json!("calc/src"));
            },
        ),
        (
            "no repository",
            true,
            "not a git repository",
            |_, repo, _| {
                std::fs::remove_dir_all(repo.join(".git")).expect("remove");
            },
        ),
        ("an address", true, "cannot change to", |run, _, _| {
            edit_task(run, |task| {
                task["repo"] = json!("https://localhost/calc.git")
            });
        }),
        (
            "a link",
            true,
            "src/link.rs is a link in this commit",
            |run, repo, _| {
                std::os::unix::fs::symlink("lib.rs", repo.join("src/link.rs")).expect("link");
                let id = commit(repo);
                edit_task(run, |task| task["revision"] = json!(id));
            },
        ),
        (
            "a submodule",
            true,
            "deep is a submodule in this commit",
            |run, repo, id| {
                git(
                    repo,
                    &[
                        "update-index",
                        "--add",
                        "--cacheinfo",
                        &format!("160000,{id},deep"),
                    ],
                )
                .expect("entry");
                git(
                    repo,
                    &[
                        "-c",
                        "user.name=p",
                        "-c",
                        "user.email=p@localhost",
                        "commit",
                        "-q",
                        "-m",
                        "deep",
                    ],
                )
                .expect("commit");
                let id = ask(repo, &["rev-parse", "HEAD"]);
                edit_task(run, |task| task["revision"] = json!(id));
            },
        ),
    ];
    for (label, starts, expected, edit) in cases {
        let model = fake_ollama(vec![Reply::Answer(FIXED)]);
        let (run, repo, id) = of_a_commit("commit-refused", &model);
        edit(&run, &repo, &id);
        let before = files(&repo);
        let (code, output) = run.once();
        let said = output["stderr"].as_str().unwrap_or_default();
        assert!(
            code == 1 && said.contains(expected),
            "{label}: {code} {output}"
        );
        assert_eq!((model.hits(), model.warmups()), (0, 0), "{label}");
        assert!(files(&repo) == before, "{label}");
        assert_eq!(run.root.join("state").exists(), starts, "{label}");
        assert_eq!(left_in_temp(&run), Vec::<PathBuf>::new(), "{label}");
        let _ = std::fs::remove_dir_all(&run.root);
    }
}

/// The text says that a commit is the other way, and what a run does not see then.
#[test]
fn a_clone_without_a_revision_is_refused_and_the_text_says_what_else_to_do() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let (run, _, _) = of_a_commit("no-revision", &model);
    edit_task(&run, |task| {
        task.as_object_mut().expect("an object").remove("revision");
    });
    let (code, output) = run.once();
    let said = output["stderr"].as_str().unwrap_or_default();
    let other_way = "you can also name a commit of it in revision. The run then works on that commit, without what is not committed yet.";
    assert!(code == 1 && said.contains(other_way), "{output}");
    assert_eq!((model.hits(), model.warmups()), (0, 0));
    let _ = std::fs::remove_dir_all(&run.root);
}

/// Put a `git` first in the `PATH` of this run that does all that Git does, but waits when the
/// run comes to `step`. It goes away with the run. Gives the file that says that it waits.
fn wait_at(run: &mut Run, step: &str) -> PathBuf {
    let (bin, mark) = (run.root.join("bin"), run.root.join("waits"));
    let path = std::env::var("PATH").expect("PATH");
    std::fs::create_dir_all(&bin).expect("mkdir");
    let script = format!(
        "#!/bin/sh\ncase \" $* \" in *' {step} '*)\n  : > '{}'\n  while kill -0 $PPID 2>/dev/null; do sleep 0.05; done\n  exit 1\nesac\nPATH='{path}' exec git \"$@\"\n",
        mark.display()
    );
    std::fs::write(bin.join("git"), script).expect("git");
    let program = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(bin.join("git"), program).expect("mode");
    run.env
        .push(("PATH".to_owned(), format!("{}:{path}", bin.display())));
    mark
}

/// Killed between the copy of the commit and the entry that says which base the run has.
#[test]
fn a_run_that_was_killed_while_it_froze_the_commit_freezes_it_again() {
    for step in ["commit-tree", "checkout"] {
        let model = fake_ollama(vec![Reply::Answer(FIXED)]);
        let (mut run, repo, _) = of_a_commit("commit-killed", &model);
        let before = files(&repo);
        let waits = wait_at(&mut run, step);
        let mut child = run
            .command()
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn");
        wait_until(step, || waits.exists());
        kill_9(&mut child);
        let phases = |run: &Run| -> Vec<String> {
            let entries = run.journal();
            let phase = |entry: &Value| entry["phase"].as_str().unwrap_or_default().to_owned();
            entries
                .iter()
                .map(phase)
                .filter(|phase| !phase.starts_with("lease"))
                .collect()
        };
        assert_eq!(phases(&run), ["started"], "{step}");
        // Nobody else can read what is left of the first copy.
        let [left] = &left_in_temp(&run)[..] else {
            panic!("{step}: one directory stays");
        };
        let mode = left.metadata().expect("there").permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "{step}");

        run.env.pop();
        run.expire_lease();
        let (code, summary) = run.once();
        assert_eq!(
            (code, summary["verdict"].as_str()),
            (0, Some("PASS")),
            "{step}: {summary}"
        );
        assert_eq!(phases(&run)[..2], ["started", "base_frozen"], "{step}");
        assert!(run.state().join("work/trusted-e2").is_dir(), "{step}");
        assert!(files(&repo) == before, "{step}");
        let _ = std::fs::remove_dir_all(&run.root);
    }
}
