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

/// Settings that a person or a computer can have, in a file that a variable names: directly, or
/// as `git/…` below the directory of `XDG_CONFIG_HOME`, which is `~/.config` by default. Each of
/// them changes what a run does, unless Git does not read it. `ROOT` is the directory of
/// [`personal_files`].
const SETTINGS: [(&str, &str, &str); 14] = [
    (
        "GIT_CONFIG_GLOBAL",
        "config",
        "[core]\nhooksPath = ROOT/template/hooks",
    ),
    (
        "GIT_CONFIG_GLOBAL",
        "config",
        "[init]\ntemplateDir = ROOT/template",
    ),
    (
        "GIT_CONFIG_GLOBAL",
        "config",
        "[core]\nfsmonitor = ROOT/program",
    ),
    (
        "GIT_CONFIG_GLOBAL",
        "config",
        "[diff]\nexternal = ROOT/program",
    ),
    ("GIT_CONFIG_GLOBAL", "config", "[diff]\nnoprefix = true"),
    (
        "GIT_CONFIG_GLOBAL",
        "config",
        "[diff]\nmnemonicPrefix = true",
    ),
    ("GIT_CONFIG_GLOBAL", "config", "[color]\nui = always"),
    ("GIT_CONFIG_GLOBAL", "config", "[core]\nautocrlf = true"),
    (
        "GIT_CONFIG_GLOBAL",
        "config",
        "[core]\nexcludesFile = ROOT/ignored",
    ),
    (
        "GIT_CONFIG_GLOBAL",
        "config",
        "[core]\nattributesFile = ROOT/filtered\n[filter \"x\"]\nclean = ROOT/program\nsmudge = ROOT/program",
    ),
    ("GIT_CONFIG_SYSTEM", "config", "[diff]\nnoprefix = true"),
    ("XDG_CONFIG_HOME", "config", "[diff]\nnoprefix = true"),
    ("XDG_CONFIG_HOME", "ignore", "tests/"),
    ("XDG_CONFIG_HOME", "attributes", "*.rs text eol=crlf"),
];

/// What the settings name, in `root`: a program and hooks that write their name to `log` and
/// fail, and lists of files.
fn personal_files(root: &Path) {
    std::fs::create_dir_all(root.join("template/hooks")).expect("mkdir");
    let log = root.join("log");
    let text = format!("#!/bin/sh\necho \"$0\" >> '{}'\nexit 1\n", log.display());
    for name in [
        "program",
        "template/hooks/pre-commit",
        "template/hooks/post-checkout",
    ] {
        let path = root.join(name);
        std::fs::write(&path, &text).expect("program");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("mode");
    }
    std::fs::write(root.join("ignored"), "tests/\n").expect("write");
    std::fs::write(root.join("filtered"), "*.rs filter=x\n").expect("write");
}

/// Write one of the [`SETTINGS`] and no other, and give the variable that leads Git to it.
fn write_setting(root: &Path, (variable, file, text): (&str, &str, &str)) -> (String, String) {
    let home = root.join("settings");
    let file = home.join("git").join(file);
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("git")).expect("mkdir");
    let text = text.replace("ROOT", &root.display().to_string());
    std::fs::write(&file, text + "\n").expect("settings");
    let named = match variable {
        "XDG_CONFIG_HOME" => home,
        _ => file,
    };
    (variable.to_owned(), named.display().to_string())
}

/// What a run comes to: its exit code, its verdict, its base and its patch.
fn result(settings: Vec<(String, String)>) -> (i32, String, String, String) {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let mut run = Run::new("settings", &model.url);
    let date = "2026-12-12T12:00:00Z";
    for name in ["GIT_AUTHOR_DATE", "GIT_COMMITTER_DATE"] {
        run.env.push((name.to_owned(), date.to_owned()));
    }
    run.env.extend(settings);
    let (code, summary) = run.once();
    let base = run.state().join("work/trusted-e1");
    let base = git(&base, &["rev-parse", "HEAD"]).unwrap_or_default();
    let patch = run.root.join("evidence/settings/candidate.diff");
    let patch = std::fs::read_to_string(patch).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&run.root);
    (code, summary["verdict"].to_string(), base, patch)
}

/// A run follows from its inputs, so a person with other settings gets the same base, the same
/// patch and the same verdict.
#[test]
fn a_run_is_the_same_whatever_settings_a_person_has() {
    let root = molly_verify::scratch_dir("person");
    personal_files(&root);
    let plain = result(Vec::new());
    assert_eq!((plain.0, plain.1.as_str()), (0, "\"PASS\""));
    let mut wrong = Vec::new();
    for setting in SETTINGS {
        let other = result(vec![write_setting(&root, setting)]);
        let ran = std::fs::read_to_string(root.join("log")).unwrap_or_default();
        let _ = std::fs::remove_file(root.join("log"));
        if other != plain || !ran.is_empty() {
            wrong.push(format!("{setting:?}: {} {}, ran {ran:?}", other.0, other.1));
        }
    }
    let _ = std::fs::remove_dir_all(&root);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Git reads `~/.gitconfig` when `GIT_CONFIG_GLOBAL` is not there. So a run that only takes the
/// variable of a person away gets the settings that this person keeps out.
#[test]
fn a_run_does_not_bring_back_the_settings_at_home() {
    let home = molly_verify::scratch_dir("home");
    std::fs::create_dir_all(&home).expect("mkdir");
    std::fs::write(home.join(".gitconfig"), "[diff]\nnoprefix = true\n").expect("settings");
    let mut settings = vec![
        ("HOME".to_owned(), home.display().to_string()),
        ("GIT_CONFIG_GLOBAL".to_owned(), "/dev/null".to_owned()),
    ];
    // Cargo looks for its own files at home too.
    let real = std::env::var("HOME").expect("HOME");
    for (name, directory) in [("CARGO_HOME", ".cargo"), ("RUSTUP_HOME", ".rustup")] {
        let value = std::env::var(name).unwrap_or(format!("{real}/{directory}"));
        settings.push((name.to_owned(), value));
    }
    let (code, verdict, ..) = result(settings);
    let _ = std::fs::remove_dir_all(&home);
    assert_eq!((code, verdict.as_str()), (0, "\"PASS\""));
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

/// The model sees the file that it rewrites, and a run writes the reply before it asks the
/// verifier. So a path out of the copy is refused before both. A `.git` with this reply in it
/// would lead every later Git command of the run to the repository of the person.
#[test]
fn a_run_writes_to_no_file_that_is_not_in_its_copy() {
    let root = molly_verify::scratch_dir("outside");
    let repo = real(&root);
    let before = files(&repo);
    let reply = format!("```rust\ngitdir: {}\n```\n", repo.join(".git").display());
    let reply: &'static str = Box::leak(reply.into_boxed_str());
    let absolute = repo.join("notes.txt").display().to_string();
    let up = format!("{}{absolute}", "../".repeat(40).trim_end_matches('/'));
    let new = repo.join("deep/new.rs").display().to_string();
    for file in [absolute.as_str(), &up, &new, ".git", ".GIT"] {
        let model = fake_ollama(vec![Reply::Answer(reply)]);
        let run = with_own_files(Run::new("outside", &model.url));
        let task = std::fs::read_to_string(&run.task).expect("task.json");
        let mut task: serde_json::Value = serde_json::from_str(&task).expect("json");
        task["authorized_files"] = serde_json::json!([file]);
        std::fs::write(&run.task, task.to_string()).expect("task.json");

        let (code, output) = run.once();
        assert_untouched(file, &repo, &before);
        assert_eq!((model.warmups(), model.hits()), (0, 0), "{file}: {output}");
        let message = output["stderr"].as_str().expect("stderr");
        assert!(code != 0 && message.contains(file), "{file}: {message}");
        assert!(!run.root.join("state").exists(), "{file}: nothing started");
        let _ = std::fs::remove_dir_all(&run.root);
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// A link in the repository is the other way out: every part of this path is a plain name.
#[test]
fn a_run_does_not_write_through_a_link_in_the_repository() {
    let root = molly_verify::scratch_dir("through-a-link");
    let repo = real(&root);
    let before = files(&repo);
    for file in ["src/out/notes.txt", "src/out/new.rs"] {
        let model = fake_ollama(vec![Reply::Answer(FIXED)]);
        let run = with_own_files(Run::new("link", &model.url));
        let task = std::fs::read_to_string(&run.task).expect("task.json");
        let task = task.replace("[\"src/lib.rs\"]", &format!("[\"{file}\"]"));
        assert!(task.contains(file));
        std::fs::write(&run.task, task).expect("task.json");
        let link = run.task.with_file_name("calc/src/out");
        std::os::unix::fs::symlink(&repo, &link).expect("link");

        let (code, output) = run.once();
        assert_untouched(file, &repo, &before);
        assert_eq!((model.warmups(), model.hits()), (0, 0), "{file}: {output}");
        let message = output["stderr"].as_str().expect("stderr");
        let expected = format!("fixture contains a symlink: {}", link.display());
        assert!(code == 1 && message.contains(&expected), "{message}");
        let _ = std::fs::remove_dir_all(&run.root);
    }
    let _ = std::fs::remove_dir_all(&root);
}
