//! A small repository for the tests in this crate.

use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::contain::Containment;
use crate::{Kind, Request, Task, VerificationCommand, git, scratch_dir};

/// How a program in PHP begins.
pub(crate) const PHP: &str = "#!/usr/bin/env php\n<?php\n";

/// Pest and PHPUnit in small. A test file has a line for each case: a class and a name. The
/// code under test is `src/code.sh`. Its function `outcome` says what becomes of a case. As
/// `pest` it leaves out everything up to the first `P\` of a class in its report, like Pest.
/// A run goes to a shell, because the code under test is written for one.
pub(crate) const PROGRAM: &str = r#"#!/usr/bin/env php
<?php
$run = <<<'SH'
while [ $# -gt 0 ]; do
  case "$1" in
    --log-junit) out=$2; shift 2;;
    --*) shift;;
    *) break;;
  esac
done
cases() { find "$@" -name '*.php' | sort | xargs cat; }
. ./src/code.sh
echo '<testsuites>' > "$out"
cases "$@" | while read -r class name; do
  result=$(outcome "$class" "$name")
  case "$0" in */pest) class=${class#*P\\};; esac
  echo "<testcase class=\"$class\" name=\"$name\">${result:+<$result/>}</testcase>" >> "$out"
done
echo '</testsuites>' >> "$out"
! grep -q '<failure/>' "$out"
SH;
$at = array_search('--list-tests-xml', $argv);
if ($at === false) {
    pcntl_exec('/bin/sh', ['-c', $run, ...$argv]);
}
eval('namespace PHPUnit\Framework; abstract class TestCase {}');
$files = array_slice($argv, $at + 2);
sort($files);
$list = "<testSuite><tests>\n";
foreach ($files as $file) {
    foreach (file($file, FILE_IGNORE_NEW_LINES) as $case) {
        [$class, $name] = explode(' ', $case, 2);
        $list .= "<testClass name=\"$class\"><testMethod name=\"$name\"/></testClass>\n";
        load($class, $file);
    }
}
file_put_contents($argv[$at + 1], "$list</tests></testSuite>\n");

// Make the class as Pest does: with the file in it.
function load(string $class, string $file): void
{
    if (! class_exists($class)) {
        $parts = explode('\\', $class);
        $name = array_pop($parts);
        $space = $parts === [] ? '' : 'namespace '.implode('\\', $parts).'; ';
        $file = var_export(realpath($file), true);
        eval("{$space}class $name extends \\PHPUnit\\Framework\\TestCase { static \$__filename = $file; function test_a() {} }");
    }
}
"#;

/// A repository with one commit, next to an empty scratch directory. Both are removed at the
/// end of a test.
pub(crate) struct Repository {
    root: PathBuf,
    pub base: String,
    pub task: Task,
}

impl Repository {
    pub(crate) fn new(label: &str, files: &[(&str, &str)]) -> Self {
        let mut repository = Self {
            root: scratch_dir(label),
            base: String::new(),
            task: Task {
                id: "t".to_owned(),
                authorized_files: Vec::new(),
                protected: Vec::new(),
                required_tests: None,
                verification: Vec::new(),
            },
        };
        std::fs::create_dir_all(repository.scratch()).expect("create the scratch directory");
        std::fs::create_dir_all(repository.path()).expect("create the repository");
        git(&repository.path(), &["init", "-q", "-b", "main"]).expect("git init");
        repository.base = repository.commit(files);
        repository
    }

    pub(crate) fn path(&self) -> PathBuf {
        self.root.join("repo")
    }

    pub(crate) fn scratch(&self) -> PathBuf {
        self.root.join("scratch")
    }

    /// Write files into the working tree.
    pub(crate) fn write(&self, files: &[(&str, &str)]) {
        for (path, text) in files {
            write(&self.path().join(path), text);
        }
    }

    /// Write a program into the working tree. One in PHP needs `php` in the `PATH`.
    pub(crate) fn program(&self, path: &str, text: &str) {
        if text.starts_with(PHP) {
            let php = Command::new("php").arg("--version").output();
            assert!(
                php.is_ok_and(|output| output.status.success()),
                "these tests run PHP programs: put php into the PATH"
            );
        }
        self.write(&[(path, text)]);
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(self.path().join(path), mode).expect("set the mode");
    }

    /// The diff of a candidate that writes these files. The working tree stays as it is.
    pub(crate) fn diff(&self, files: &[(&str, &str)]) -> String {
        self.write(files);
        git(&self.path(), &["add", "-A", "--force"]).expect("git add");
        let diff = git(
            &self.path(),
            &["diff", "--cached", "--no-renames", &self.base],
        );
        git(&self.path(), &["reset", "-q", "--hard", &self.base]).expect("git reset");
        diff.expect("git diff")
    }

    /// Write files and commit everything that Git does not ignore. Gives the revision.
    pub(crate) fn commit(&self, files: &[(&str, &str)]) -> String {
        self.write(files);
        let name = ["-c", "user.name=t", "-c", "user.email=t@localhost"];
        git(&self.path(), &["add", "-A"]).expect("git add");
        let commit = ["-c", "commit.gpgsign=false", "commit", "-q", "-m", "files"];
        git(&self.path(), &[&name[..], &commit[..]].concat()).expect("git commit");
        let revision = git(&self.path(), &["rev-parse", "HEAD"]).expect("git rev-parse");
        revision.trim().to_owned()
    }

    /// The name of the object of a file at `HEAD`, and the path of the file that holds it.
    pub(crate) fn object(&self, file: &str) -> (String, PathBuf) {
        let name = git(&self.path(), &["rev-parse", &format!("HEAD:{file}")]).expect("a name");
        let (directory, rest) = name.trim().split_at(2);
        let objects = self.path().join(".git/objects");
        (name.trim().to_owned(), objects.join(directory).join(rest))
    }

    /// Add a test command to the task.
    pub(crate) fn command(&mut self, words: &str) {
        self.task.verification.push(VerificationCommand {
            cmd: words.split_whitespace().map(str::to_owned).collect(),
            timeout_s: 60,
            kind: Kind::Test,
        });
    }

    /// Call `check` with a request about this repository and its task.
    pub(crate) fn request<T>(&self, check: impl FnOnce(&Request<'_>) -> T) -> T {
        check(&Request {
            repo: &self.path(),
            frozen_base: &self.base,
            candidate_base: &self.base,
            diff: b"",
            task: &self.task,
            scratch: &self.scratch(),
            tools: tools(),
        })
    }
}

impl Drop for Repository {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The containment of a verification in the scratch directory of `request`: on macOS the
/// sandbox, which has to pass its self-test.
pub(crate) fn contained(request: &Request<'_>, workspace: &Path) -> Containment {
    let protected = crate::protected::protected_files(request)
        .expect("the protected files")
        .into_iter()
        .map(|file| workspace.join(file))
        .filter(|file| file.exists())
        .collect::<Vec<_>>();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let owner = std::os::unix::fs::MetadataExt::uid(
        &std::fs::metadata(request.scratch).expect("the scratch directory"),
    );
    let tools = crate::tools::checked(
        request.tools,
        &[request.scratch, request.repo, workspace],
        home.as_deref(),
        owner,
    )
    .expect("the tool directories pass their checks");
    Containment::start(request.scratch, request.repo, workspace, &protected, &tools)
        .expect("the sandbox passes its self-test")
}

/// The tool settings of these tests: the directory of `php` as this test process finds it
/// (`MOLLY_TEST_PATH_DIRS`, else its own `PATH`), as a person names it in `verifier.path_dirs`.
/// Laravel Herd keeps PHP under the home directory, which the sandbox denies otherwise.
pub(crate) fn tools() -> &'static crate::ToolSettings {
    static TOOLS: std::sync::OnceLock<crate::ToolSettings> = std::sync::OnceLock::new();
    TOOLS.get_or_init(|| {
        let (dirs, missing) = crate::found_dirs(&["php"]);
        for program in missing {
            eprintln!("skipped: {program} is not on this machine, so no test can run it");
        }
        crate::ToolSettings {
            path_dirs: dirs.iter().map(|dir| dir.display().to_string()).collect(),
            state_root: None,
            fenced: Vec::new(),
        }
    })
}

/// Whether `php` was found. A test that needs it says `skipped: php` and passes when not.
pub(crate) fn has_php() -> bool {
    let found = !tools().path_dirs.is_empty();
    if !found {
        eprintln!("skipped: php is not on this machine");
    }
    found
}

pub(crate) fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("create a directory");
    std::fs::write(path, text).expect("write a file");
}

/// Each file below a directory with its size, the time of its last change and its content.
pub(crate) fn files(directory: &Path) -> Vec<(PathBuf, u64, i64, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(directory).expect("a directory") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            let meta = std::fs::metadata(&path).expect("a file");
            let bytes = std::fs::read(&path).expect("the bytes");
            found.push((path, meta.len(), meta.mtime_nsec(), bytes));
        }
    }
    found.sort();
    found
}
