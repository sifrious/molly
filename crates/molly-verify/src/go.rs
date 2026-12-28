//! One `go test`: the packages that it has, the tests that the frozen base declares in them, and
//! what became of each one.
//!
//! Go runs no code of a package while it compiles, so `go list` can say which test files each
//! package has before any code of the candidate runs. The names of the tests come from the text of
//! the protected files at the frozen base. `go test -json` says what became of them. The test
//! program is also the program of the candidate, so what it prints is checked, not trusted: see
//! [`suspects`].

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::cases::{Case, first_ten};
use crate::command::{Output, Scrubber, run_command, tail};
use crate::contain::{Containment, Isolation};
use crate::runner::{TestRunner, test_runner};
use crate::{Request, VerificationCommand};

#[path = "go/names.rs"]
mod names;

use names::test_names;

/// The files that say which modules Go builds. Go reads the nearest ones above a package.
const MODULE_FILES: [&str; 3] = ["go.mod", "go.sum", "go.work"];

/// How the record of a Go command names what it gets on top of the environment of every command.
pub(crate) const ENVIRONMENT: &str = "; for Go also GOCACHE and GOPATH (in the scratch directory) GOMODCACHE (as the verifier has it, never written in the sandbox) GOENV=off GOFLAGS=-buildvcs=false GOPROXY=off GOSUMDB=off GOTOOLCHAIN=local GOWORK (go.work at the root of the workspace, or off)";

/// Parts of the messages of Go about this machine, not about the code: a module that is not in the
/// cache, which Go then tries to write there, another version of Go than the module needs, and an
/// installation that cannot be read.
const MACHINE: [&str; 4] = [
    "GOPROXY=off",
    "operation not permitted",
    "GOTOOLCHAIN=local",
    "cannot find GOROOT",
];

/// Whether a command starts Go or its formatter.
pub(crate) fn is_go(cmd: &[String]) -> bool {
    cmd.first()
        .and_then(|program| Path::new(program).file_name())
        .is_some_and(|name| name == "go" || name == "gofmt")
}

/// Whether Go looks for tests in this file. It ignores `testdata`, `vendor`, and every name that
/// begins with `_` or a dot.
pub(crate) fn is_test_file(path: &str) -> bool {
    path.ends_with("_test.go")
        && path.split('/').all(|part| {
            !part.starts_with('_')
                && !part.starts_with('.')
                && part != "testdata"
                && part != "vendor"
        })
}

/// Where Go keeps the modules that it has downloaded: `GOMODCACHE`, `pkg/mod` in the first entry
/// of `GOPATH`, or `~/go/pkg/mod`. `None` when the directory is not there.
pub(crate) fn module_cache() -> Option<PathBuf> {
    let variable = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let path = if let Some(path) = variable("GOMODCACHE") {
        PathBuf::from(path)
    } else if let Some(paths) = variable("GOPATH") {
        std::env::split_paths(&paths).next()?.join("pkg/mod")
    } else {
        PathBuf::from(variable("HOME")?).join("go/pkg/mod")
    };
    path.is_absolute()
        .then(|| std::fs::canonicalize(path).ok())
        .flatten()
        .filter(|path| path.is_dir())
}

/// The variables of a Go command. Go reads no settings of the user, asks no server, downloads no
/// other version of itself, and looks for no `go.work` above the workspace.
pub(crate) fn environment(workspace: &Path, scratch: &Path) -> Vec<(&'static str, OsString)> {
    // Go compares the paths in it with its own directory, which has no link in its path.
    let root = std::fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
    let work = root.join("go.work");
    let work = if work.is_file() {
        work.into_os_string()
    } else {
        "off".into()
    };
    let modules = module_cache().unwrap_or_else(|| scratch.join("go-modules"));
    vec![
        ("GOCACHE", scratch.join("go-build").into_os_string()),
        ("GOPATH", scratch.join("go-path").into_os_string()),
        ("GOMODCACHE", modules.into_os_string()),
        ("GOENV", "off".into()),
        ("GOFLAGS", "-buildvcs=false".into()),
        ("GOPROXY", "off".into()),
        ("GOSUMDB", "off".into()),
        ("GOTOOLCHAIN", "local".into()),
        ("GOWORK", work),
    ]
}

/// The module files that no command may change or add: those of the base, and those at the root of
/// the workspace. One command could send the next one to other code with them.
pub(crate) fn module_files(base: &[String]) -> BTreeSet<String> {
    let mut files: BTreeSet<String> = base
        .iter()
        .filter(|path| {
            path.rsplit('/')
                .next()
                .is_some_and(|name| MODULE_FILES.contains(&name))
        })
        .cloned()
        .collect();
    files.extend(MODULE_FILES.map(str::to_owned));
    files.insert("vendor/modules.txt".to_owned());
    files
}

/// The names of the tests in each Go test file among `files`, at the frozen base, or the error of
/// Git. A file without a test, such as one with helpers, has an empty list.
pub(crate) fn declared(
    request: &Request<'_>,
    files: &[String],
) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut answer = BTreeMap::new();
    for file in files.iter().filter(|file| is_test_file(file)) {
        let text = crate::git(
            request.repo,
            &["show", &format!("{}:{file}", request.frozen_base)],
        )?;
        answer.insert(file.clone(), test_names(&text));
    }
    Ok(answer)
}

/// What `go list` says about one package.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Package {
    dir: PathBuf,
    import_path: String,
    /// The command does not name it: another package needs it.
    dep_only: bool,
    for_test: String,
    test_go_files: Vec<String>,
    #[serde(rename = "XTestGoFiles")]
    x_test_go_files: Vec<String>,
    ignored_go_files: Vec<String>,
}

/// The tests in one file of a package.
#[derive(Debug, Clone, PartialEq, Eq)]
struct File {
    path: String,
    package: String,
    tests: Vec<String>,
}

/// What one `go test` of the task has to confirm.
#[derive(Debug, Default)]
pub(crate) struct Plan {
    /// The number of tests in each file that the command runs.
    pub numbers: BTreeMap<String, usize>,
    files: Vec<File>,
    /// The files that the build constraints leave out on this machine.
    ignored: BTreeSet<String>,
    /// Why nobody knows which files the command runs.
    unknown: Option<String>,
    /// Why Go cannot run here. It says nothing about the candidate.
    unavailable: Option<String>,
}

/// The plan of each `go test`, by its place in the task.
pub(crate) type Plans = BTreeMap<usize, Plan>;

/// Ask Go which test files the packages of each `go test` have. Has to run before any code of the
/// candidate. `go list` compiles nothing and runs nothing.
pub(crate) fn plans(
    request: &Request<'_>,
    workspace: &Path,
    declared: &BTreeMap<String, Vec<String>>,
    scrub: &Scrubber,
    contain: &Containment,
) -> Plans {
    let mut plans = Plans::new();
    let root = std::fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
    for (number, command) in request.task.verification.iter().enumerate() {
        if test_runner(&command.cmd) != Some(TestRunner::Go) {
            continue;
        }
        let fields = "-json=Dir,ImportPath,DepOnly,ForTest,TestGoFiles,XTestGoFiles,IgnoredGoFiles";
        let words = ["go", "list", "-deps", "-test", fields];
        let question = VerificationCommand {
            cmd: words
                .iter()
                .map(|word| (*word).to_owned())
                .chain(
                    command
                        .cmd
                        .iter()
                        .skip(2)
                        .filter(|word| is_for_list(word))
                        .cloned(),
                )
                .collect(),
            ..command.clone()
        };
        let output = run_command(workspace, request.scratch, &question, &[], scrub, contain);
        plans.insert(number, plan(&output, &root, declared, scrub));
    }
    plans
}

/// Whether `go list` needs this word of a `go test`: the packages, and the option that selects
/// other files.
fn is_for_list(word: &str) -> bool {
    !word.starts_with('-') || word == "-race"
}

/// The plan that the answer of `go list` gives.
fn plan(
    output: &Output,
    root: &Path,
    declared: &BTreeMap<String, Vec<String>>,
    scrub: &Scrubber,
) -> Plan {
    // Without a list every test of the task is expected, so the command cannot confirm less.
    let everything = |unknown: String, unavailable: Option<String>| Plan {
        numbers: declared
            .iter()
            .filter(|(_, tests)| !tests.is_empty())
            .map(|(file, tests)| (file.clone(), tests.len()))
            .collect(),
        unknown: Some(unknown),
        unavailable,
        ..Plan::default()
    };
    if let Some(error) = output.record["error"].as_str() {
        return everything(error.to_owned(), Some(error.to_owned()));
    }
    let complained = scrub.clean(&output.stderr);
    if output.record["exit_code"] != json!(0) {
        let line = |parts: &[&str]| {
            complained
                .lines()
                .find(|line| parts.iter().any(|part| line.contains(part)))
                .map(|line| line.trim().to_owned())
        };
        let first = line(&[""]).unwrap_or_else(|| "no message".to_owned());
        return everything(format!("go list failed: {first}"), line(&MACHINE));
    }
    let packages: Result<Vec<Package>, _> = serde_json::Deserializer::from_slice(&output.stdout)
        .into_iter::<Package>()
        .collect();
    let packages = match packages {
        Ok(packages) => packages,
        Err(error) => {
            return everything(
                format!("the answer of go list cannot be read: {error}"),
                None,
            );
        }
    };
    let mut plan = Plan::default();
    for package in packages {
        // With `-test` Go also names the programs that it makes for the tests.
        if package.dep_only
            || !package.for_test.is_empty()
            || package.import_path.ends_with(".test")
        {
            continue;
        }
        let Ok(directory) = package.dir.strip_prefix(root) else {
            continue;
        };
        let path = |name: &String| directory.join(name).to_string_lossy().into_owned();
        for file in package.test_go_files.iter().chain(&package.x_test_go_files) {
            let path = path(file);
            let Some(tests) = declared.get(&path).filter(|tests| !tests.is_empty()) else {
                continue;
            };
            plan.numbers.insert(path.clone(), tests.len());
            plan.files.push(File {
                path,
                package: package.import_path.clone(),
                tests: tests.clone(),
            });
        }
        plan.ignored
            .extend(package.ignored_go_files.iter().map(path));
    }
    plan
}

/// What a person has to look at when every command passed: the files with tests that no `go test`
/// of the task runs. Nothing when the task has no `go test`, because `required` says that.
pub(crate) fn questions(plans: &Plans, declared: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    if plans.is_empty() {
        return Vec::new();
    }
    let missed = |left_out: bool| {
        first_ten(
            declared
                .iter()
                .filter(|(_, tests)| !tests.is_empty())
                .map(|(file, _)| file)
                .filter(|file| !plans.values().any(|plan| plan.numbers.contains_key(*file)))
                .filter(|file| plans.values().any(|plan| plan.ignored.contains(*file)) == left_out)
                .cloned(),
        )
    };
    [
        (
            true,
            "their build constraints leave them out on this machine",
        ),
        (false, "no go test command has their package"),
    ]
    .into_iter()
    .map(|(left_out, why)| (missed(left_out), why))
    .filter(|(files, _)| !files.is_empty())
    .map(|(files, why)| format!("required_tests_not_run: {files} ({why})"))
    .collect()
}

/// The files that the plans run, and the full names of the tests in them.
pub(crate) fn confirmed(plans: &Plans) -> (BTreeSet<String>, BTreeSet<String>) {
    let files = plans.values().flat_map(|plan| &plan.files);
    let (mut paths, mut tests) = (BTreeSet::new(), BTreeSet::new());
    for file in files {
        paths.insert(file.path.clone());
        tests.extend(
            file.tests
                .iter()
                .map(|test| format!("{}.{test}", file.package)),
        );
    }
    (paths, tests)
}

/// One line of `go test -json`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Event {
    action: String,
    package: String,
    /// The test, with the subtest after a slash. Nothing for an event of the whole package.
    test: Option<String>,
    output: String,
    elapsed: Option<f64>,
}

/// The lines of `go test -json`, or why one of them is none.
fn events(stdout: &[u8]) -> Result<Vec<Event>, String> {
    String::from_utf8_lossy(stdout)
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(at, line)| {
            serde_json::from_str(line)
                .map_err(|error| format!("line {} of go test -json: {error}", at + 1))
        })
        .collect()
}

/// Whether a line is about a connection or a port that the sandbox denied.
fn says_denied(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    lower.contains("operation not permitted")
        && [" connect: ", " bind: ", "listen "]
            .iter()
            .any(|word| lower.contains(word))
}

/// What the events of one package say about one test.
#[derive(Debug, Default)]
struct Answers<'a> {
    passed: usize,
    failed: usize,
    skipped: usize,
    elapsed: Option<f64>,
    output: String,
    /// The subtests that were skipped.
    skipped_below: Vec<&'a str>,
    /// Whether a failure, of the test or of a subtest, has no denied connection in its output.
    own_failure: bool,
}

/// What became of the test `name` of `package`, with its subtests.
fn answers<'a>(events: &'a [Event], package: &str, name: &str) -> Answers<'a> {
    let mut answers = Answers::default();
    let below = format!("{name}/");
    let mut outputs: BTreeMap<&str, String> = BTreeMap::new();
    let mut failed: BTreeSet<&str> = BTreeSet::new();
    for event in events.iter().filter(|event| event.package == package) {
        let Some(test) = event.test.as_deref() else {
            continue;
        };
        if test != name && !test.starts_with(&below) {
            continue;
        }
        match event.action.as_str() {
            "output" => {
                outputs.entry(test).or_default().push_str(&event.output);
                answers.output.push_str(&event.output);
            }
            "fail" => {
                failed.insert(test);
                answers.failed += usize::from(test == name);
            }
            "pass" => answers.passed += usize::from(test == name),
            "skip" if test == name => answers.skipped += 1,
            "skip" => answers.skipped_below.push(test),
            _ => {}
        }
        if test == name && event.elapsed.is_some() {
            answers.elapsed = event.elapsed;
        }
    }
    answers.own_failure = failed
        .iter()
        .filter(|test| {
            // A test fails when a subtest does. Only the innermost failure has a reason.
            let below = format!("{test}/");
            !failed.iter().any(|other| other.starts_with(&below))
        })
        .any(|test| {
            !outputs
                .get(test)
                .is_some_and(|output| output.lines().any(says_denied))
        });
    answers
}

impl Answers<'_> {
    /// Why the test does not count as passed. `declared` is how many files of the package declare
    /// a test with this name: a package and its external tests can both have one.
    fn problem(&self, declared: usize) -> Option<String> {
        if self.failed > 0 {
            let denied = !self.own_failure;
            return Some(if denied { "error" } else { "failure" }.to_owned());
        }
        if self.skipped > 0 {
            return Some("skipped".to_owned());
        }
        if let Some(test) = self.skipped_below.first() {
            return Some(format!("skipped {test}"));
        }
        match self.passed {
            0 => Some("not reported".to_owned()),
            passed if passed == declared => None,
            passed => Some(format!("reported {passed} times instead of {declared}")),
        }
    }
}

/// The cases of the files of `plan`, each with its entry for the record, and after them the other
/// tests that failed.
fn cases(plan: &Plan, events: &[Event], scrub: &Scrubber) -> (Vec<Case>, Vec<Value>) {
    let mut cases = Vec::new();
    let mut shown = Vec::new();
    let mut add = |file: Option<&File>, package: &str, name: &str| {
        let answers = answers(events, package, name);
        let declared = plan
            .files
            .iter()
            .filter(|file| file.package == package && file.tests.iter().any(|test| test == name))
            .count();
        let problem = answers.problem(declared.max(1));
        let status = match problem.as_deref() {
            None => "passed",
            Some("failure") => "failed",
            Some("error") => "errored",
            Some(text) if text.starts_with("skipped") => "skipped",
            Some(_) => "not_run",
        };
        let failed = matches!(status, "failed" | "errored");
        let seconds = answers.elapsed.filter(|seconds| *seconds >= 0.0);
        shown.push(json!({
            "class": package,
            "name": name,
            "file": file.map(|file| &file.path),
            "status": status,
            "failure_class": null,
            "message": failed.then(|| message(&answers.output, scrub)).flatten(),
            "duration_ms": seconds.map(|seconds| (seconds * 1000.0).round() as u64),
        }));
        cases.push(Case {
            class: file.map_or(package, |file| &file.path).to_owned(),
            name: name.to_owned(),
            problem,
            ..Case::default()
        });
    };
    for file in &plan.files {
        for test in &file.tests {
            add(Some(file), &file.package, test);
        }
    }
    let others: BTreeSet<(&str, &str)> = events
        .iter()
        .filter(|event| event.action == "fail")
        .filter_map(|event| Some((event.package.as_str(), event.test.as_deref()?)))
        .filter(|(package, test)| {
            !test.contains('/')
                && !plan.files.iter().any(|file| {
                    file.package == *package && file.tests.iter().any(|name| name == test)
                })
        })
        .collect();
    for (package, test) in others {
        add(None, package, test);
    }
    (cases, shown)
}

/// The first 500 characters of what a failed test printed, without the lines that Go adds.
fn message(output: &str, scrub: &Scrubber) -> Option<String> {
    let lines: Vec<&str> = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("=== ") && !line.starts_with("--- "))
        .collect();
    let text = scrub.clean(lines.join("\n").as_bytes());
    (!text.is_empty()).then(|| text.chars().take(500).collect())
}

/// The packages of the plan that Go did not report as passed exactly once.
fn unconfirmed_packages(plan: &Plan, events: &[Event]) -> Vec<String> {
    let packages: BTreeSet<&str> = plan
        .files
        .iter()
        .map(|file| file.package.as_str())
        .collect();
    packages
        .into_iter()
        .filter(|package| {
            let ended: Vec<&str> = events
                .iter()
                .filter(|event| event.package == **package && event.test.is_none())
                .map(|event| event.action.as_str())
                .filter(|action| matches!(*action, "pass" | "fail" | "skip"))
                .collect();
            ended != ["pass"]
        })
        .map(str::to_owned)
        .collect()
}

/// The output of a command that Go cannot run on this machine.
fn not_started(command: &VerificationCommand, reason: &str) -> Output {
    Output {
        record: json!({"cmd": command.cmd, "exit_code": null, "timed_out": false, "error": reason}),
        stdout: Vec::new(),
        stderr: Vec::new(),
        times: None,
    }
}

/// The output of a `go vet` when a `go test` of the task cannot run on this machine. It needs the
/// same modules, and would exit 1 as if the candidate were wrong. `None` for any other command.
pub(crate) fn vet_unavailable(command: &VerificationCommand, plans: &Plans) -> Option<Output> {
    if !command
        .cmd
        .starts_with(&["go".to_owned(), "vet".to_owned()])
    {
        return None;
    }
    let reason = plans.values().find_map(|plan| plan.unavailable.as_ref())?;
    Some(not_started(command, reason))
}

/// Run a `go test` with its report on stdout. `-count=1` keeps Go from repeating an old result.
/// The record has the command of the task, the options that were added, and the text of the output
/// instead of the lines in JSON.
pub(crate) fn run_go_test(
    request: &Request<'_>,
    workspace: &Path,
    command: &VerificationCommand,
    plan: &Plan,
    scrub: &Scrubber,
    contain: &Containment,
) -> (Output, Result<Vec<Case>, String>) {
    if let Some(reason) = &plan.unavailable {
        return (not_started(command, reason), Err(reason.clone()));
    }
    let added = ["-json", "-count=1"];
    let mut asked = command.clone();
    asked.cmd.splice(2..2, added.map(str::to_owned));
    let mut output = run_command(workspace, request.scratch, &asked, &[], scrub, contain);
    output.record["cmd"] = json!(command.cmd);
    if output.record["error"].is_string() {
        return (output, Err("the command did not start".to_owned()));
    }
    output.record["added"] = json!(added);
    let events = match events(&output.stdout) {
        Ok(events) => events,
        Err(error) => return (output, Err(error)),
    };
    let text: String = events.iter().map(|event| event.output.as_str()).collect();
    let text = scrub.clean(text.as_bytes());
    output.record["stdout_tail"] = json!(tail(&text));
    let (cases, shown) = cases(plan, &events, scrub);
    output.record["cases"] = json!(shown);
    let passed = output.record["exit_code"] == json!(0);
    if !passed && matches!(contain.isolation(), Isolation::Contained(..)) {
        if let Some(line) = text.lines().find(|line| says_denied(line)) {
            let line: String = line.trim().chars().take(300).collect();
            output.record["network_denied"] = json!(line);
        }
    }
    if passed {
        if let Some(reason) = &plan.unknown {
            return (output, Err(reason.clone()));
        }
        let packages = unconfirmed_packages(plan, &events);
        if !packages.is_empty() {
            let packages = packages.join(", ");
            return (
                output,
                Err(format!(
                    "go test did not report these packages as passed once: {packages}"
                )),
            );
        }
    }
    (output, Ok(cases))
}

/// The blocker of a `gofmt -l` that exited 0 and named files. It names a file that it would write
/// in another way, and exits 0.
pub(crate) fn not_formatted(command: &VerificationCommand, output: &Output) -> Option<String> {
    if command.cmd.first().is_none_or(|word| word != "gofmt")
        || output.record["exit_code"] != json!(0)
    {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let files = first_ten(
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .map(str::to_owned),
    );
    (!files.is_empty()).then(|| format!("not_formatted: {} named {files}", command.cmd.join(" ")))
}

/// The packages that need a person, as the text of an import in lower case. Their names count too:
/// a file can import one at the base already, and then the diff has only the use.
const PACKAGES: [(&str, &str); 5] = [
    ("\"syscall\"", "can end or replace the process"),
    ("golang.org/x/sys", "can end or replace the process"),
    ("\"flag\"", "ends the process with exit 0 for -h"),
    ("\"unsafe\"", "reaches past the language"),
    ("\"plugin\"", "loads other code"),
];

/// The package of the test program. A test file has a use for it.
const TESTING: (&str, &str) = ("\"testing\"", "reaches the test program from other code");

/// What a line of Go may not hold without a person reading it, in lower case: a way to end the
/// test program before its tests, to reach past the language, or to print what it prints.
const SUSPECT: [(&str, &str); 15] = [
    ("\"-h\"", "asks for the help that ends the process"),
    ("\"--h\"", "asks for the help that ends the process"),
    ("\"-help\"", "asks for the help that ends the process"),
    ("\"--help\"", "asks for the help that ends the process"),
    ("go:linkname", "reaches past the language"),
    ("#include", "changes code in C"),
    ("#cgo", "changes code in C"),
    (".newfile", "writes to its own output through a file"),
    ("--- pass", "prints a go test result line"),
    ("=== run", "prints a go test result line"),
    ("\\x16", "prints the marker of go test -json"),
    ("\\u0016", "prints the marker of go test -json"),
    ("\\026", "prints the marker of go test -json"),
    ("\\u00000016", "prints the marker of go test -json"),
    ("\u{16}", "prints the marker of go test -json"),
];

/// The names that a line may not have as a word of their own, whatever is around them.
const WORDS: [(&str, &str); 3] = [
    ("Exit", "ends the process"),
    ("Args", "changes the options of the test program"),
    TEST_MAIN,
];

/// The function that Go calls in place of the tests. When it returns, the process ends with exit 0.
const TEST_MAIN: (&str, &str) = ("TestMain", "decides which tests run");

/// What a test file may not use of `testing`, which it can import: `testing.Main` ends the process.
/// The words count without the package, which can have another name or be on the line before.
const TESTING_WORDS: [(&str, &str); 2] = [
    ("Main", "runs other tests and ends the process"),
    ("MainStart", "runs other tests"),
];

/// Whether `code` has the exported name `word` on its own, called or not. Go tells upper case from
/// lower case, so a variable `exit` is none.
fn has_word(code: &str, word: &str) -> bool {
    code.match_indices(word).any(|(at, _)| {
        !code[..at].ends_with(in_name) && !code[at + word.len()..].starts_with(in_name)
    })
}

fn in_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether `code` uses something of the package that has this name in its file. Spaces and comments
/// can come before the dot. A field of the same name, as in `point.C.x`, is none.
fn uses(code: &str, package: &str) -> bool {
    code.match_indices(package).any(|(at, _)| {
        let before = &code[..at];
        if before.ends_with(in_name) || before.trim_end().ends_with('.') {
            return false;
        }
        let mut after = code[at + package.len()..].trim_start();
        while let Some(comment) = after.strip_prefix("/*") {
            after = comment
                .split_once("*/")
                .map_or("", |(_, after)| after.trim_start());
        }
        after.starts_with('.') && !after.starts_with("..")
    })
}

/// The line with a space for each block comment. One that does not end takes the rest.
fn without_block_comments(mut line: &str) -> String {
    let mut code = String::new();
    while let Some((before, comment)) = line.split_once("/*") {
        code.push_str(before);
        code.push(' ');
        line = comment.split_once("*/").map_or("", |(_, after)| after);
    }
    code + line
}

/// What a line imports, if it is an import.
struct Import<'a> {
    /// The line has the word `import`.
    keyword: bool,
    /// The name in front of the path: empty when there is none, or `.` or `_`.
    name: &'a str,
    /// Empty when the path can only be on the next line.
    path: &'a str,
}

/// The parts of a piece of a line that could be an import, whatever its spacing and parentheses.
fn import(part: &str) -> Option<Import<'_>> {
    let part = part.trim();
    let keyword = part.strip_prefix("import");
    let spec = keyword.unwrap_or(part).trim_start();
    let spec = spec.strip_prefix('(').unwrap_or(spec).trim_start();
    let (name, path) = match spec.split_once('"') {
        Some((name, rest)) => {
            let (path, after) = rest.split_once('"')?;
            let after = after.trim_start().trim_start_matches(')').trim_start();
            if !after.is_empty() && !after.starts_with("//") {
                return None;
            }
            (name.trim(), path)
        }
        None => (spec.split("//").next().unwrap_or_default().trim(), ""),
    };
    Some(Import {
        keyword: keyword.is_some(),
        name,
        path,
    })
}

/// The pieces of a line that could each be an import, without block comments. The line has `"` for
/// each backtick. It can begin inside a comment, so what follows each end of a comment is read too.
/// A line of an import group does not say that it is one, so any line that could be one counts.
fn import_parts(line: &str) -> Vec<String> {
    let after_comments = line
        .match_indices("*/")
        .map(|(at, end)| &line[at + end.len()..]);
    std::iter::once(line)
        .chain(after_comments)
        .flat_map(|code| {
            without_block_comments(code)
                .split(';')
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// What makes an import on this line suspect, beside the packages in [`PACKAGES`].
fn suspect_imports(line: &str) -> Vec<(&'static str, &'static str)> {
    let mut found = Vec::new();
    for part in import_parts(line) {
        let Some(Import {
            keyword,
            name,
            path,
        }) = import(&part)
        else {
            continue;
        };
        if name == "." {
            found.push(("import .", "hides the package of a name, such as os.Exit"));
        }
        if path == "C" && (name.is_empty() || keyword) {
            found.push(("import \"c\"", "runs code in C"));
        }
        let is_name = name != "return" && name.chars().all(|c| in_name(c) || c == '.');
        let mut escapes = path.split('\\').skip(1);
        if is_name && escapes.any(|code| code.starts_with(['x', 'u', 'U', '0', '1'])) {
            found.push(("import with an escape", "hides which package it is"));
        }
    }
    found
}

/// A suspect package under the name that a file gives it.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Named {
    /// `.` when the file uses its names without a package.
    name: String,
    path: String,
    why: &'static str,
}

/// The suspect packages that these lines import.
fn suspect_packages(path: &str, lines: &[Line<'_>]) -> BTreeSet<Named> {
    let mut found = BTreeSet::new();
    let testing = (!path.ends_with("_test.go")).then_some(TESTING);
    for line in lines {
        let text = line.text.replace('\r', "").replace('`', "\"");
        for part in import_parts(&text) {
            let Some(import) = import(&part) else {
                continue;
            };
            let quoted = format!("\"{}\"", import.path);
            let package = PACKAGES
                .into_iter()
                .chain(testing)
                .find(|(pattern, _)| quoted.contains(pattern));
            let Some((_, why)) = package else {
                continue;
            };
            let name = match import.name {
                "" => import.path.rsplit('/').next().unwrap_or_default(),
                name => name,
            };
            if name == "." || (name != "_" && name.chars().all(in_name)) {
                found.insert(Named {
                    name: name.to_owned(),
                    path: import.path.to_owned(),
                    why,
                });
            }
        }
    }
    found
}

/// The Go files that the candidate changed, each with all its lines, as a diff of Git. The diff of
/// the candidate is no source for them: it does not show the imports of the base, nor the text of a
/// file that it copies or moves. Has to run before any code of the candidate, on a workspace whose
/// changes are in the index.
pub(crate) fn changes(request: &Request<'_>, workspace: &Path) -> Result<String, String> {
    let diff = String::from_utf8_lossy(request.diff).to_lowercase();
    if !diff.contains(".go") {
        return Ok(String::new());
    }
    let words = [
        "diff",
        "--cached",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--text",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "--unified=99999999",
        request.frozen_base,
        "--",
        ":(icase)*.go",
    ];
    Ok(crate::git(workspace, &words)?)
}

/// A line of a changed file, without those that the candidate removed.
struct Line<'a> {
    added: bool,
    text: &'a str,
}

/// The lines of each file in a diff of Git.
fn files_in(diff: &str) -> Vec<(&str, Vec<Line<'_>>)> {
    let mut files: Vec<(&str, Vec<Line<'_>>)> = Vec::new();
    let mut in_hunk = false;
    for line in diff.lines() {
        // Every line of a hunk begins with a space, a plus, a minus or a backslash.
        if let Some(header) = line.strip_prefix("diff --git ") {
            let path = header.rsplit_once(" b/").map_or(header, |(_, path)| path);
            files.push((path.trim_matches('"'), Vec::new()));
            in_hunk = false;
        } else if line.starts_with("@@ ") {
            in_hunk = true;
        } else if let (true, Some((_, lines))) = (in_hunk, files.last_mut()) {
            if let Some(text) = line.strip_prefix('+') {
                lines.push(Line { added: true, text });
            } else if let Some(text) = line.strip_prefix(' ') {
                lines.push(Line { added: false, text });
            }
        }
    }
    files
}

/// The lines of Go that the candidate added and that could end the test program or print its
/// result, one blocker for each file and pattern. A changed test file with a `TestMain` counts also
/// when the base has that line: without its `m.Run()` no test runs. `changes` is what [`changes`]
/// gives. It is the part of the `output_forgery` check that knows Go: a tripwire, not a proof.
pub(crate) fn suspects(changes: &str) -> Vec<String> {
    let mut found = BTreeSet::new();
    for (path, lines) in files_in(changes) {
        let packages = suspect_packages(path, &lines);
        for line in &lines {
            let mut named = suspects_in_line(path, line.text, &packages);
            if !line.added {
                named.retain(|(word, _)| path.ends_with("_test.go") && word == TEST_MAIN.0);
            }
            for (pattern, why) in named {
                found.insert(format!("output_forgery_suspect: {path}: {pattern} ({why})"));
            }
        }
    }
    found.into_iter().collect()
}

/// What is suspect in one line, with the reason.
fn suspects_in_line(path: &str, line: &str, packages: &BTreeSet<Named>) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut name = |pattern: &str, why: &str| found.push((pattern.to_owned(), why.to_owned()));
    let raw = line.contains('`');
    let line = line.trim().replace('`', "\"");
    // Go drops a carriage return in a raw string, and an import path can be one. Between words it
    // is a space.
    let code = line.replace('\r', " ");
    let line = line.replace('\r', "");
    let lower = line.to_lowercase();
    // A line that begins like a comment can be the end of a raw string or of a comment.
    if lower.is_empty()
        || (lower.starts_with("//")
            && !lower.starts_with("//go:")
            && !raw
            && !lower.contains("*/")
            // The comment above `import "C"` is code in C.
            && !lower.contains("#include")
            && !lower.contains("#cgo"))
    {
        return found;
    }
    let testing = (!path.ends_with("_test.go")).then_some(TESTING);
    for (pattern, why) in PACKAGES.into_iter().chain(testing).chain(SUSPECT) {
        if lower.contains(pattern) {
            name(pattern, why);
        }
    }
    let of_testing = TESTING_WORDS
        .into_iter()
        .filter(|_| path.ends_with("_test.go"));
    for (word, why) in WORDS.into_iter().chain(of_testing) {
        if has_word(&code, word) {
            name(word, why);
        }
    }
    if uses(&code, "C") {
        name("C.", "runs code in C");
    }
    for (pattern, why) in suspect_imports(&line) {
        name(pattern, why);
    }
    for package in packages {
        let (path, why) = (&package.path, package.why);
        if package.name == "." || uses(&code, &package.name) {
            let pattern = format!("{}.", package.name.trim_end_matches('.'));
            name(&pattern, &format!("uses \"{path}\", which {why}"));
        }
        // A set of flags is a variable, and ends the process like the package does.
        if path == "flag" && has_word(&code, "Parse") {
            name("Parse", "ends the process with exit 0 for -h");
        }
    }
    found
}

#[cfg(test)]
#[path = "go/tests.rs"]
mod tests;
