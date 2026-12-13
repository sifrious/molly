//! A run works in a repository of its own. It never writes to the one whose files it copies,
//! and not to one that the environment names, as it does in a Git hook.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use molly_verify::git;
use support::files::{copy, with_own_files};
use support::{FIXED, Reply, Run, fake_ollama, fixtures};

/// A repository that a person works in, with a commit and a new file that is staged.
fn real(root: &Path) -> PathBuf {
    let repo = root.join("real");
    copy(&fixtures().join("calc"), &repo);
    let person = [
        "-c",
        "user.name=person",
        "-c",
        "user.email=person@localhost",
    ];
    for step in [
        &["init", "-q", "-b", "main"][..],
        &["add", "-A"],
        &[
            &person[..],
            &["-c", "commit.gpgsign=false", "commit", "-q", "-m", "work"],
        ]
        .concat(),
    ] {
        git(&repo, step).expect("git");
    }
    std::fs::write(repo.join("notes.txt"), "not committed yet").expect("write");
    git(&repo, &["add", "notes.txt"]).expect("git");
    repo
}

/// Every file below a directory, with what is in it. With `.git`, these are the branches, the
/// index, the objects and the list of worktrees too.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(dir).expect("directory").flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            let bytes = std::fs::read(&path).expect("file");
            found.insert(path, bytes);
        }
    }
    found
}

fn assert_untouched(label: &str, dir: &Path, before: &BTreeMap<PathBuf, Vec<u8>>) {
    let after = files(dir);
    let changed: BTreeSet<&Path> = before
        .keys()
        .chain(after.keys())
        .filter(|path| before.get(*path) != after.get(*path))
        .map(|path| path.strip_prefix(dir).expect("inside"))
        .collect();
    assert!(changed.is_empty(), "{label}: the run wrote {changed:?}");
}

/// What each case sets. The first three name parts of the repository of the person. With a
/// setting or a template, a hook of the person stops the commit of the run.
fn environments(repo: &Path, template: &Path) -> Vec<(&'static str, Vec<(&'static str, PathBuf)>)> {
    let (dir, text) = (repo.join(".git"), |value: &str| PathBuf::from(value));
    vec![
        (
            "a hook",
            vec![
                ("GIT_DIR", dir.clone()),
                ("GIT_WORK_TREE", repo.to_owned()),
                ("GIT_INDEX_FILE", dir.join("index")),
            ],
        ),
        (
            "a hook, without the directory of the files",
            vec![
                ("GIT_DIR", dir.clone()),
                ("GIT_INDEX_FILE", dir.join("index")),
            ],
        ),
        (
            "objects",
            vec![("GIT_OBJECT_DIRECTORY", dir.join("objects"))],
        ),
        (
            "git -c",
            vec![
                ("GIT_CONFIG_COUNT", text("1")),
                ("GIT_CONFIG_KEY_0", text("core.hooksPath")),
                ("GIT_CONFIG_VALUE_0", template.join("hooks")),
            ],
        ),
        (
            "a template",
            vec![("GIT_TEMPLATE_DIR", template.to_owned())],
        ),
        (
            "an author",
            vec![
                ("GIT_AUTHOR_NAME", text("person")),
                ("GIT_COMMITTER_EMAIL", text("person@localhost")),
            ],
        ),
    ]
}

/// A template of a repository with a hook that stops every commit.
fn refusing_template(root: &Path) -> PathBuf {
    let template = root.join("template");
    let hook = template.join("hooks/pre-commit");
    std::fs::create_dir_all(template.join("hooks")).expect("mkdir");
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n").expect("hook");
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).expect("mode");
    template
}

#[test]
fn a_run_makes_its_base_in_its_own_repository_whatever_the_environment_names() {
    let first = Run::new("environment", "");
    let repo = real(&first.root);
    let before = files(&repo);
    for (label, variables) in environments(&repo, &refusing_template(&first.root)) {
        let model = fake_ollama(vec![Reply::Answer(FIXED)]);
        let mut run = Run::new("environment", &model.url);
        for (name, value) in variables {
            run.env.push((name.to_owned(), value.display().to_string()));
        }
        let (code, summary) = run.once();
        assert_untouched(label, &repo, &before);
        let base = run.state().join("work/trusted-e1");
        assert!(base.join(".git").is_dir(), "{label}: {summary}");
        let commits = git(&base, &["log", "--format=%an %ce %s"]).expect("log");
        assert_eq!(commits, "molly molly@localhost fixture base\n", "{label}");
        // The verifier reads the base and the protected files from there too.
        let verdict = summary["verdict"].as_str();
        assert_eq!((code, verdict), (0, Some("PASS")), "{label}");
        let _ = std::fs::remove_dir_all(&run.root);
    }
    let _ = std::fs::remove_dir_all(&first.root);
}

/// In a clone, `.git` is a directory. In a linked worktree it is a file that names the real
/// repository. The model is not asked.
#[test]
fn a_run_refuses_the_repository_of_a_person_and_leaves_it_alone() {
    for linked in [false, true] {
        let model = fake_ollama(vec![Reply::Answer(FIXED)]);
        let run = with_own_files(Run::new("refused", &model.url));
        let repo = real(&run.root);
        let named = run.task.with_file_name("calc");
        std::fs::remove_dir_all(&named).expect("the plain copy");
        if linked {
            let path = named.to_string_lossy();
            git(&repo, &["worktree", "add", "-q", "-b", "work", &path]).expect("worktree");
            std::fs::write(named.join("src/lib.rs"), "not committed yet").expect("write");
        } else {
            std::fs::rename(&repo, &named).expect("rename");
        }

        let before = files(&run.root);
        let (code, output) = run.once();
        let said = output["stderr"].as_str().unwrap_or_default();
        let expected = format!("repo has a .git entry: {}", named.join(".git").display());
        assert!(code == 1 && said.starts_with(&expected), "{code} {output}");
        std::fs::remove_dir_all(run.root.join("state")).expect("the state of the run");
        assert_untouched("a run that is refused", &run.root, &before);
        assert_eq!((model.hits(), model.warmups()), (0, 0));
        let _ = std::fs::remove_dir_all(&run.root);
    }
}
