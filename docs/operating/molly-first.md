# Molly first: routing code changes through the local loop

> For maintainers and the agents that work on this portfolio. This describes what `molly-core run` can take today (Milestone 1, MME-9517 and MME-9523), how to run it, what to record, and when direct coding is still allowed. Update it whenever the loop or verifier gains a capability.

The rule: **the model proposes, Rust enforces, the independent verifier decides.** If a change fits the loop, it goes through the loop. The person or agent that opens the pull request still reviews the diff. A `PASS` means the scope checks held and the protected tests ran and passed. It does not mean the change is good. On macOS the commands of the verifier run in a sandbox without the home directory and the network, and on other systems they do not ([how the verifier contains the commands](../rust/verifier-isolation.md)).

## What the loop supports today

| Area | Today |
| --- | --- |
| Command | `molly-core run --task <task.json> --workflow <workflow.yaml> --evidence <dir> [--ollama <url>] [--loop <loop.json>]`. With `--loop`, [the loop's records decide first](../rust/loop.md#start-a-run-from-the-loop). |
| Task format | JSON: `id`, `title`, `description`, `repo` (a directory, relative to the task file), optionally `revision` ([a commit of that repository](#a-commit-of-your-repository)), `symbols`, `acceptance`, `authorized_files`, `protected`, optionally `required_tests` ([which tests have to run](#which-tests-have-to-run)) and `references` ([code that the model has to look at](#code-that-the-model-has-to-look-at)), `verification` (`[{ "cmd": [...], "timeout_s": N }]`, with `"kind": "gate"` for a command that only has to exit 0) |
| Target repository | A commit of a Git repository on this computer, or a plain directory without a `.git` entry ([how to choose](#2-say-what-the-run-works-on)). The loop makes a repository of its own with these files as one commit, the frozen base, and only reads yours. The copy leaves out `target/`, files named `.env` and the links in the `vendor/` at the root. Any other symlink refuses the repository. Without a `revision` it refuses a clone and a linked worktree. A PHP project also needs its packages: with a `revision` they come from the `vendor/` of the folder, [when they are the right ones](#the-packages-of-a-php-project). |
| Git | 2.29 or later. With an older one every verdict is `NOT_RUN`, with `workspace_unavailable` ([why](../rust/verifier-isolation.md)). |
| Model | Local Ollama only, on a loopback `http://` URL. The stage model is set in the workflow; the shipped workflow uses `nemotron-3.5-super:120b-a12b-nvfp4` (79 GB; it needs a Mac with 96 GB). It is a reasoning model and its first request after loading takes minutes (5 m 40 s measured), so the shipped `implement` stage sets `warmup: true`, `keep_alive: -1` and `request_timeout_s: 1800` (see Request limits). A request that still exceeds the timeout ends the run as `NOT_RUN`. Its answers have no output limit by default, and an answer that Ollama still cuts off ends the run as `NOT_RUN` with `model_output_truncated` ([limit the output of Ollama](../providers.md#limit-the-output-of-ollama)). A model that is not pulled ends the run as `NOT_RUN` with `local_model_unavailable`, and the error names the model and says to `ollama pull` it. Smaller models still work; set `model` on the `implement` and `repair` stages, and drop the warm-up keys if you do not need them. |
| Request limits | Optional keys on the `implement` stage (`agent.patch`). The repair stage uses the same values, and a workflow that sets them on any other stage is refused. `request_timeout_s`: seconds allowed for one model request, default 600, at most 86400. `keep_alive`: seconds Ollama keeps the model loaded after a request, `-1` for forever; omitted means Ollama's own default. `warmup: true`: one empty request before the first attempt, recorded as `model.warmup`, so loading costs are not charged to a timed attempt. A failed warm-up ends the run as `NOT_RUN` with the blockers `local_model_unavailable` and `warmup_failed`, before any attempt. A resumed run does not warm the model again once its first request has a reply in the journal. A request that times out ends the run as `NOT_RUN`. |
| Edits | Exact find/replace edits to the files in `authorized_files`, as one JSON object in a `json` code block: `{"edits": [{"path", "find", "replace"}], "new_files": [{"path", "content"}]}`. Each `find` has to occur exactly once in the file. `new_files` holds the complete contents of a file that does not exist yet, and the run refuses a reply that replaces a whole file that exists ([reply formats](../rust/command-journal.md#reply-formats)). A task with `"bounded_edit": false` asks for whole files instead: a task with one file gets the complete new contents of that file in a code block, and a task with more gets [the files envelope](../../crates/molly-run/src/reply.rs). A task with a `bounded_edit` object asks for [one pinned edit](#opt-in-bounded-edits). The model has to be shown every authorized file that exists. The name of the first authorized file says what the prompt calls the repository: a Rust crate for `.rs`, a PHP project for `.php`, and a repository for any other. |
| Context | The authorized file, then the `references` of the task, then the tests that have to run, then the other files below a `tests/` directory, at any depth, that mention a task symbol. Each of these goes in whole or not at all, within `retrieval.max_context_tokens` ([what the model sees](#what-the-model-sees)). |
| Attempts | `implement` `max_attempts` plus one `repair`. A repair sees the verifier's blockers, the stdout and stderr tails of one command (compiler errors included) and its own previous candidate diff. The command is the first test command that failed, or the first gate that failed when no test command did. When every command exited 0 and a protected test was still not reported, the tails are those of the last test command. A repair whose prompt or candidate is unchanged stops with `repair_no_progress` instead of being sent or verified again. |
| Verifier runners | `cargo test` is confirmed by file: a test program must have run every test of each file that has to run, and each must have passed ([tests with Cargo](../rust/verifier-isolation.md#tests-with-cargo)). `cargo fmt --check` and `cargo clippy` can be gates: a gate that fails gives `FAIL`, one that exits 0 changes nothing, and a task with only gates gives `REVIEW_REQUIRED` ([which options a gate can have](../rust/verifier-isolation.md#gates)). `vendor/bin/pest` and `vendor/bin/phpunit` with paths are confirmed by class: the report must have every test that the PHP files have in the frozen base, and each must have passed ([tests with Pest and PHPUnit](../rust/verifier-isolation.md#tests-with-pest-and-phpunit)). `vendor/bin/pint --test` can be a gate. Any other command (`composer test`, `php artisan test`, Pest with an option) that exits 0 gives `REVIEW_REQUIRED`, never `PASS`. |
| Refusals | A `revision` that is no full id of a commit, a commit that the repository does not have or that has a link or a submodule, a `vendor/` without the packages that the commit names, a directory with a `.git` entry at any depth, a path in `authorized_files`, `protected`, `required_tests` or `references` that is empty, not inside the repository or in a `.git` directory, an entry of `references` with a wrong range or that shows the model what it sees anyway, an entry of `required_tests` that `protected` does not cover or that selects a test below a `target` directory, a task that names a `.env`, a file below a `target` directory or a build-control file in `authorized_files`, a `.env` or a file below a `target` directory in `references`, an entry of `verification` that is no command or a gate that is not accepted (all before the model is asked), empty diff, stale base, symlink/gitlink/binary patches, paths outside the authorized set, build-control files (`Cargo.toml`, `Cargo.lock`, `build.rs`, `rust-toolchain*`, `rustfmt.toml`, `clippy.toml`, `.cargo/`, `.git*`, `composer.json`, `composer.lock`, `phpunit.xml`, `pint.json`, `tests/Pest.php`, the `vendor/` at the root, other manifests) even when authorized, changed protected files, unknown workflow keys, hosted inference, workflows without independent verification. |
| Evidence | `<evidence>/<run id>/`: `task.json`, `workflow.yaml`, `pack.json`, `candidate.diff`, `verdict.json`, `verify/attempt-N/`, `model-requests.jsonl`, `accounting.json`, `events.jsonl` and `bundle.sha256`. Secrets and local paths are replaced ([secrets in a run](#secrets-in-a-run)). |
| Run record | `<state>/<run id>/journal.jsonl` is the only record of what a run did: its status, result and receipts are worked out from it ([the run journal](../rust/command-journal.md)). The same `--run-id` replays a finished run and resumes one that was killed. A run that an earlier version started and did not finish cannot be resumed, and a run directory without a `journal.jsonl` holds no run. Both are refused and left as they are, with a message that says to start a new run. |
| Isolation | On macOS each verifier command runs under `sandbox-exec` after a self-test. It has no network, cannot read the home directory or Cargo credentials, cannot write outside the scratch directory or change a protected file, and has recorded process, resident-memory, CPU and file-size ceilings. The verifier kills every process left in the sandbox after each command. A failed self-test gives `NOT_RUN` with `isolation_unavailable`. The `isolation` object in `verdict.json` records the controls, values and remaining gaps ([the sandbox on macOS](../rust/verifier-isolation.md#the-sandbox-on-macos)). |
| Not yet | PHP tests that start in another way than `vendor/bin/pest` or `vendor/bin/phpunit`, cancellation and rollback, graph retrieval, and an OS sandbox for the Rust verifier on Linux. |

## When to use the loop

Use it when **all** of these hold:

1. The tests run with `cargo test`, or with `vendor/bin/pest` or `vendor/bin/phpunit` and the paths of test files.
2. The change fits in one source file that is not a build-control file, and that file plus the tests that have to run fits in the context budget (roughly 6,000 tokens, or 24 KB).
3. The behavior can be stated as a test that fails today. You write that test first.
4. No new dependency, feature flag or manifest change is needed.

Typical fits: a validation rule, a refusal, a parser edge case, a bug with a failing test, a small pure function.

## How to run it

### 1. Write the failing test first

Add the test to the crate's test file in a fresh worktree of `origin/main`. Run it and confirm it fails for the right reason. That test is the contract. The model never sees a passing version of it, and the verifier refuses any change to it.

### 2. Say what the run works on

Name a commit of your repository. When that does not work, for example because a PHP project has no `composer.lock` in its commits, export a clean copy.

#### A commit of your repository

Put the path of the repository in `repo`, and the full id of a commit in `revision`:

```json
"repo": "/path/to/molly",
"revision": "55d21f85b55303fe9669c8dc57f9ca03cca7f839"
```

`git rev-parse HEAD` prints the id. The test from step 1 has to be in that commit, so commit it on a branch of your own first. The run does not see what you have not committed.

The run only reads your repository. It copies that one commit, and works in a repository of its own. A clone, a bare repository and a linked worktree will do, and so will a commit that no branch has any more. `repo` has to be the top of the repository. It is always a path, so an address such as `https://…` is not there. Once the base is frozen, a run does not look at your repository any more, also when another process continues it.

The base has every file as the commit has it, also one that `.gitignore` names. Only the `.env` files, the directories named `target` and the links in the `vendor/` at the root are missing, as in a copy of a directory. When nothing is left out, the base has the same tree as your commit. `verdict.json` names your commit in `source_revision`. `frozen_base` is the commit of the run.

A task is refused before anything starts, with exit code 1, when `revision` is a branch, a tag or a short id:

```text
revision is main. Give the full id of a commit, 40 or 64 characters of 0-9 and a-f, because a name can mean another commit tomorrow. This prints the id: git rev-parse 'main^{commit}'
```

These are refused before the model is asked, with exit code 1 too. Give the task a clean copy then:

* A commit with a link or a submodule. The message has the path.
* A commit with a file that your disk cannot hold as it is. On a Mac these are two names that differ only in the case of letters. A file with Windows line ends that `.gitattributes` calls `text` is another case. The message has the path.

On the way, the whole commit is in a directory `molly-revision-…` in the temp directory, with any `.env` that somebody committed. Only you can read it, and it goes away when the base is frozen. If you kill a run in that moment, remove the directory yourself.

#### The packages of a PHP project

A commit does not have the packages that Composer installs. So when a command of the task runs a program from `vendor/bin/`, the run copies `vendor/` from the folder that `repo` names. The packages there have to be the ones that the commit names. `molly-core` compares `vendor/composer/installed.json` in the folder with `composer.lock` in the commit: the name, the version and the reference of each package, the development packages too. Another branch can be checked out in the folder, and its own `composer.lock` does not matter.

When the packages are not the same, the run copies nothing and ends with `NOT_RUN` and exit code 3 before the model is asked. This happens after a `git pull` without a `composer install`. The summary names the code in `preflight`, and `verdict.json` has the blocker:

```text
composer_lock_mismatch: repo /path/to/project: verification runs vendor/bin/pest, and vendor/ does not have the packages that composer.lock of this commit names: acme/more 2.0.0 is too much, acme/tool is 1.3.0 and not 1.2.0. Check out this commit, here or in a worktree, run composer install there, and name that directory in repo.
```

These end the run in the same way, each with a code of its own:

* The commit has no `composer.lock`, with `composer_lock_missing`. Composer advises this for a package that other projects install, and then nothing says which packages the commit needs. Commit the file, or give the task [a clean copy](#a-clean-copy) with its `vendor/`.
* The folder has no `vendor/composer/installed.json`, or one that cannot be read, with `vendor_unavailable`. A bare repository never has it.
* `vendor/` is a link, as some people make it in a worktree, with `vendor_unavailable`. It can lead to the packages of another commit. Remove the link, and run `composer install` in the worktree.

Earlier versions ended these runs with exit code 1 and wrote no evidence. [What a run checks before the model is asked](../rust/preflight.md) lists every check and its code.

`molly-core` never starts Composer, and it writes nothing into your folder. Links, `.env` files and `.git` entries in `vendor/` stay out of the copy. It names the links and the `.env` files on stderr. A package from a `path` repository is such a link, so the run does not have it. When the tests load such a package, through its `autoload`, a Laravel provider in `extra.laravel.providers` or a line of `vendor/composer/autoload_files.php`, the run ends with `NOT_RUN` and `linked_package_missing` before the model is asked, with a `revision` and without one. Install with `COMPOSER_MIRROR_PATH_REPOS=1 composer install`, and Composer copies the package. A linked package that nothing loads only gets a warning.

When the commit has a `vendor/composer/installed.json` itself, it brings its own packages, and the folder is not asked. They have to be the ones that `composer.lock` of the commit names, else the run ends with `NOT_RUN` and `composer_lock_mismatch`.

The comparison does not see these:

* A file that somebody changed in a package.
* The files that Composer makes from `autoload` in `composer.json`. They are the ones of the folder. When the commit has another namespace or directory there, run `composer install` on that commit.
* Another package with the same version, when Composer has no reference for it.
* A package whose directory is gone, when `installed.json` still names it.

So the last line of `uncertainty` in `verdict.json` says that the packages are not from `source_revision`.

#### A clean copy

The loop copies its `repo` directory into a new Git repository and commits there, so give it a directory without a `.git` entry.

```bash
rsync -a --exclude .git --exclude target --exclude vendor --exclude node_modules \
  <worktree>/ <pilot>/<task>/repo/
```

A task with PHP commands needs the packages, so copy `vendor/` too: leave out `--exclude vendor`, and run `composer install --prefer-dist` in the worktree first. The loop copies the packages into the run, and the verifier copies them from there into its own workspace. Both leave out links and `.env` files. A link refuses the repository everywhere but in the `vendor/` at the root. The packages in the copy have to be the ones that its `composer.lock` names, else the run ends with `NOT_RUN` and `composer_lock_mismatch`.

`molly-core` looks at every name before it copies the first file. When it finds an entry named `.git`, as a directory, a file or a link, at any depth and in any case of letters, it copies nothing and the run ends with exit code 1:

```text
repo has a .git entry: /pilot/task/repo/.git. A run commits in its copy of the repository, so the copy must not lead to a real one. Give the task a copy without it, for example made with rsync -a --exclude .git. If repo is a repository of yours, you can also name a commit of it in revision. The run then works on that commit, without what is not committed yet.
```

In a linked worktree, `.git` is a file that leads to the real repository. Earlier versions copied it, and the run then made its commits on the branch of the worktree. They also took a normal clone, and worked in a copy of its whole history. If a task of yours names a clone, add a `revision`, or run the command above and name the copy.

Do not use `git archive` for this repository: `export-ignore` attributes drop `crates/`, `docs/` and the Cargo files.

#### What holds for both

You can start a run from a Git hook. Git tells a hook which repository it works on in variables such as `GIT_DIR` and `GIT_INDEX_FILE`. `molly-core` starts Git without the variables that begin with `GIT_`, so a run does not touch the repository of the hook. Only `GIT_AUTHOR_DATE` and `GIT_COMMITTER_DATE` stay.

Your Git settings do not change a run. `molly-core` starts Git so that it reads no settings, ignored files or attributes from your home directory or from the computer, and runs no hook. Earlier versions read them, and a setting such as `diff.noprefix`, `color.ui = always` or a program in `diff.external` made a correct candidate end in `FAIL`.

The loop leaves directories named `target` and files named exactly `.env` out of its copy, at any depth. A check could print a `.env`, and then its values would be in the evidence. In the `vendor/` at the root it leaves out links instead of `target`, because Composer makes a link for a package that comes from another directory. When there is a `.env` or such a link, `molly-core` says so once, on stderr, when the run starts:

```text
repo.warn: left out .env, tests/.env. A run works without the .env files of its repository, so that no value in them reaches the model or the evidence, and without the links in its vendor/. A check that needs one of them fails.
```

If a check needs settings, put made-up values in a file with another name, such as `.env.testing`.

### 3. Write the task

```json
{
  "id": "short-kebab-id",
  "title": "Refuse a zero retrieval budget",
  "description": "State the behavior precisely, including the exact error text the test checks. The model sees the protected test files too, so do not copy them here.",
  "repo": "repo",
  "symbols": ["load_workflow"],
  "acceptance": ["cargo test passes for crates/molly-run/tests/workflow.rs", "protected tests are unchanged"],
  "authorized_files": ["crates/molly-run/src/workflow.rs"],
  "protected": ["crates/molly-run/tests/workflow.rs", "Cargo.toml", "Cargo.lock"],
  "verification": [{"cmd": ["cargo", "test", "--offline", "-j", "2", "-p", "molly-run", "--test", "workflow", "--", "--test-threads=2"], "timeout_s": 900}]
}
```

To have the formatting and the lints checked in the same run, add gates in front of the test command:

```json
{"cmd": ["cargo", "fmt", "--all", "--check"], "timeout_s": 60, "kind": "gate"},
{"cmd": ["cargo", "clippy", "--offline", "-j", "2", "-p", "molly-run", "--all-targets", "--", "-D", "warnings"], "timeout_s": 900, "kind": "gate"}
```

A candidate that is right and not formatted then ends in `FAIL`, and the repair gets the difference that `cargo fmt` printed. When a test fails too, the repair gets the output of the tests, and the blockers name both commands. [Gates](../rust/verifier-isolation.md#gates) lists the options that a gate can have.

A task for a PHP file names the test file in its command, and can have Pint as a gate:

```json
"authorized_files": ["src/Verification/CompletionGate.php"],
"protected": ["tests/Unit/CompletionGateTest.php"],
"verification": [
  {"cmd": ["vendor/bin/pint", "--test", "src/Verification/CompletionGate.php"], "timeout_s": 60, "kind": "gate"},
  {"cmd": ["vendor/bin/pest", "tests/Unit/CompletionGateTest.php"], "timeout_s": 300}
]
```

Write the paths in `authorized_files`, `protected`, `required_tests` and `references` from the top of the repository, like `src/lib.rs`. A task is refused before anything starts when a path is absolute, has `..` in it or starts with `./`:

```text
../other/notes.rs is not inside the repository. A path in authorized_files, protected, required_tests or references starts at the top of the repository, like src/lib.rs, without ./ or ../ in it.
```

Earlier versions read such a file into the prompt and wrote the reply of the model over it.

An empty path is refused in the same way, and so is a path through a directory named `.git` in any case of letters, such as `.GIT/config` or `src/.git/x.rs`. No commit has a file there:

```text
A path in authorized_files, protected, required_tests or references is empty. It names a file of the repository from its top, like src/lib.rs.
.git/config names a .git directory, and the frozen base of a run has no file in one. A path in authorized_files, protected, required_tests or references names a file of the repository, like src/lib.rs.
```

Earlier versions asked the model about a task whose entry in `protected` protected nothing, and ended a run with such a reference in `NOT_RUN`, with `reference_missing:  (not in the frozen base)`. Only the name `.git` counts. A name that some disks take for `.git`, such as `.git.` or `git~1` on Windows, or `.git` with an invisible Unicode character on HFS+, still ends late, in `reference_missing` or `required_test_missing`.

`molly-core verify` run on its own does not refuse these paths. It treats such an entry like any entry that names no file of the frozen base: the entry protects nothing and authorizes nothing, and a test that has to run gives `NOT_RUN` with `required_test_missing`.

Write a name as it is on the disk. It can hold a space, a quote or a letter such as `ü`. Some names have `ü` as one character and some as two (`u` and U+0308), and those are two different names here.

This check is about the files that Molly reads and writes for the model. A command in `verification` runs in the sandbox on macOS, which lets it write only in the scratch directory of the verifier. On other systems, and with `MOLLY_VERIFY_ALLOW_UNISOLATED=1`, it runs without one, and the code of the candidate can write wherever your user can ([what the verifier does not stop](../rust/verifier-isolation.md#what-it-does-not-stop)).

### Which tests have to run

`protected` says which files stay as they are. Without more, every test in these files also has to run and pass. A task can protect more than it runs, for example a directory of fixture crates. Name the files whose tests have to run in `required_tests` then:

```json
"protected": ["crates/molly-run/tests/**", "crates/molly-run/fixtures/**", "Cargo.toml", "Cargo.lock"],
"required_tests": ["crates/molly-run/tests/workflow.rs"],
"verification": [{"cmd": ["cargo", "test", "--offline", "-p", "molly-run", "--test", "workflow"], "timeout_s": 900}]
```

Without `required_tests`, this task ends in `FAIL` with `tests_not_confirmed` for every correct patch, because the command does not run the tests of the fixture crates.

Several `cargo test` commands can share the required tests, for example `cargo test --offline --test arith` and `cargo test --offline --test b`, or `-p calc` and `-p calcb` in a workspace. A test that one command runs and passes counts for the run, even when another command does not run it. A required test that no command passes still ends in `FAIL`, and a command that exits with anything but 0 ends in `FAIL` whatever the other commands confirm.

An entry is a path, or `dir/**` for everything below a directory, the same as in `protected`. It names files and not single tests. An entry of `protected` has to cover each one, and a directory is covered only by itself or by one above it. A task with another entry is refused before anything starts, with exit code 1:

```text
required_tests names src/lib.rs, and no entry of protected covers it. A test that has to run must be protected, so that no patch can change it.
```

A test has to be in the frozen base. When the task names a file that is not there, the run ends in `NOT_RUN` before the model is loaded, with exit code 3. This also holds for a test file that only `protected` names:

```text
required_test_missing: tests/Unit/XTest.php (not in the frozen base)
```

`dir/**` selects the files of the base and nothing more. Two kinds of tests are not among them:

* A test that a `.gitignore` names is no part of the repository. Nobody says that it is missing. Name it by its path, and the run ends in `NOT_RUN`.
* A test below a directory named `target` is not in the copy that a run works on. With `required_tests` the run says so, and stops with exit code 1. The command in step 2 leaves out these directories too, and then the run cannot know about the test.

```text
required_tests selects tests/target/aim.rs. The repository has this file, but the copy that a run works on does not, because it leaves out the target directories. So nothing would run its tests. Name the test files one by one, or give the run a repository without this build output.
```

So read `files` in the verdict of a `PASS`. It names every Rust file whose tests passed, and every PHP file in which the program found a test. A test that you miss there did not run. [The verifier](../rust/verifier-isolation.md#which-tests-have-to-run) has the other cases, such as a test that no command of the task runs.

### Code that the model has to look at

Name an example by its path and its lines, and do not copy it into the description. Molly reads the lines from the frozen base, so they are the code as it is:

```json
"authorized_files": ["crates/molly-run/src/next.rs"],
"references": [
  {"path": "crates/molly-run/src/pack.rs", "lines": "186-193"},
  {"path": "crates/molly-run/src/plan.rs"}
]
```

`lines` is the first and the last line, counted from 1. Without `lines` the model gets the whole file. An entry names one file of the repository, with no pattern and no URL. Two ranges of one file can overlap, and the model gets both as you wrote them.

In the prompt the first entry looks like this, with exactly these lines in it:

```text
<file path="crates/molly-run/src/pack.rs" lines="186-193">
```

`pack.json` has the entry too, with the `lines`, the reason `reference: the task names it` and the digest of the lines. It does not have the text.

A task with a useless entry is refused before anything starts, with exit code 1:

```text
task.json: the lines of a reference are written like "10-42", from the first to the last one and counted from 1, and not like "5-2" at line 9 column 41
references names src/lib.rs:1-20, but the model gets src/lib.rs whole, because authorized_files names it. Take this entry out.
references names src/run.rs:10-42, but another entry of references shows these lines already. Take this entry out.
references names .env. A run works without the .env files and the target directories of its repository, so the model cannot see this one.
```

A run never leaves out a reference in silence. When the model would not see one, the run ends in `NOT_RUN` before the model is loaded, with exit code 3 and one line for each of them in `verdict.json`:

```text
reference_missing: src/run.rs:10-42 (the file has 30 lines)
reference_missing: src/names.rs (not valid text)
reference_missing: vendor/acme/tool/src/Tool.php (not in the frozen base)
reference_not_shown: src/parser.rs (over max_context_tokens: 5000 of 4096 tokens)
```

The third one is a file that a `.gitignore` names, a link in `vendor/`, or a file that does not exist. The first number in the last one is what the budget would have to be for this entry. Raise `max_context_tokens`, or name fewer lines.

The references come before the tests in the budget, so a large one can leave no room for a test. The prompt names that test then ([what the model sees](#what-the-model-sees)).

### What the model sees

The model gets the text of the task and the files of `pack.json`, in this order:

1. The authorized file.
2. The `references` of the task, in the order of the task.
3. The tests that have to run: each `.rs` or `.php` file that an entry of `required_tests` selects. Without this list it is each one that an entry of `protected` selects, and that is below a `tests/` directory or is itself named `tests.rs`. They do not have to mention a task symbol.
4. Every other file below a `tests/` directory, at any depth, that mentions a task symbol. Protected fixtures and snapshots belong here.

The model gets a whole file once. A whole test that is also a reference comes at the place of the reference. A test of which only some lines are a reference still comes whole when it fits.

Inside the last two groups the files are sorted by path. A file goes in whole or not at all, and a smaller one after it can still fit. `pack.json` says for each file why it was chosen, and its `dropped` list has the ones that did not fit or are not valid text.

The model rewrites the whole authorized file, so it has to see all of it. When it cannot, the run ends in `NOT_RUN` before the model is loaded, with exit code 3 and the reason in `verdict.json`:

```text
authorized_file_not_shown: crates/molly-run/src/lib.rs (over max_context_tokens: 12232 of 4096 tokens)
authorized_file_not_shown: src/names.rs (not valid text)
authorized_file_not_shown: src/parser.rs (left out by .gitignore)
```

For the first one, raise `max_context_tokens` in your copy of the workflow, or split the file. The shipped workflow has 4,096 tokens, and 68 of the 1,017 `.rs` and `.php` files of this repository are larger than that. Earlier versions asked the model all the same, and a run could end in `PASS` with a patch that removed everything the tests did not cover.

The last one is a file that your copy has and that its `.gitignore` names. Git does not commit it, so it is not in the frozen base. Remove the line from `.gitignore` in your copy. A task with a `revision` does not have this problem, because every file of the commit is in the base.

An authorized file that does not exist yet is an empty file in the prompt. The patch creates it, with its directory. `.gitignore` does not matter for a new file.

A file that your repository has and the copy of the run does not is no new file. The run stops with exit code 1 before it asks the model:

```text
authorized_files names src/Target/aim.rs. The repository has this file, but the copy that a run works on does not, because it leaves out the .env files and the target directories. So the run cannot change it.
```

You can get this on a Mac when the directory is `src/target`: the disk takes both names for the same file. A real directory named `Target` is copied like any other. The run asks this when it freezes the base. A file that you add later changes nothing.

A test that has to run and that the model does not get does not stop the run. The prompt names it, so that the model knows about tests it does not see:

```text
These protected test files are not shown here: `crates/molly-run/tests/workflow.rs`. They run on your code too.
```

Name the lines that matter in `references`, or raise `max_context_tokens`. Earlier versions looked only in the top-level `tests/` directory, so a task for a workspace had to repeat its tests in the description. That is no longer needed.

### Workflow stage ids

Stage ids, and `retry_to` values, must be non-empty ASCII `[A-Za-z0-9_-]` after surrounding whitespace is trimmed. The trimmed value is what is stored: a unique `" inspect"` becomes `inspect`. Comparison is ASCII case-insensitive, so `retry_to: " Verify"` still names the stage `verify`. The stored `retry_to` keeps its written case (`Verify`). Duplicate and empty-after-trim errors quote the id or `retry_to` as it was written, so a trailing or all-space value stays visible. Tab and newline are escaped the way Rust's `{:?}` formats a string (`\t`, `\n`), so the error stays on one line.

### 4. Run it

```bash
molly-core run --task <pilot>/<task>/task.json \
  --workflow <pilot>/workflow.yaml --evidence <pilot>/evidence
```

Copy `crates/molly-run/fixtures/m1/workflow.yaml` and raise `max_context_tokens` if the file and tests need it. The command prints one JSON line: `run_id`, `verdict`, `evidence`, `attempts`, `failed_attempts`, `model_requests`, tokens and `wall_ms`. Exit codes are 0 for `PASS`, 1 for `FAIL`, 2 for a usage error (for example a missing flag), and 3 for any other verdict (`NOT_RUN` or `REVIEW_REQUIRED`).

On a shared machine, keep `-j 2` and `--test-threads=2` in the verification command and check memory before you start.

### 5. Review and land

1. Read `candidate.diff` yourself. A `PASS` is necessary, not sufficient.
2. Apply it verbatim to a branch from `origin/main` and commit it with the test, as the loop's commit. When `molly-core` printed `evidence.warn: candidate.diff is not the exact patch that was checked`, do not apply that file. The line names the exact patch, so apply that one. If it differs because it has a secret in it, take the secret out of the code before you commit. `molly-core show <run id>` prints the line again.
3. Run the checks that your task did not have: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and the full `cargo test`. Put any formatting or review edits in a **separate** commit, so the loop's output stays visible.
4. In this repository, copy the evidence bundle to `docs/rust/evidence/<lane>/<run id>/` and check it with `shasum -a 256 -c bundle.sha256`.
5. In the pull request body, give the ticket (`Refs <ticket>`), the run ids, the model, the verdicts and the evidence paths relative to the repository. Commits carry no tool attribution trailers.

### Secrets in a run

`molly-core` replaces secrets with `[redacted:NAME]` in everything that it hands out: every file of the evidence bundle, `molly-core show`, the dashboard and the comments in the tracker. It knows the values of the variables with a secret name in the environment of its own process, and the token shapes that [Secret redaction](../verification.md#secret-redaction) lists. The digests in `bundle.sha256` are those of the files without the secrets.

The exact texts stay in the run directory, `<state>/<run id>/`. Its journal has the replies of the model and the diffs as they were, because a process that takes over a run decides from them. Do not publish that directory. The journal keeps the digest of a prompt as it was before masking.

The model gets every prompt with its secrets masked, those in the `.env` of the repository included. `run` stops before it asks the model in two cases: `authorized_file_has_secret` when the file to rewrite holds a secret, because the model would return the file without it, and `secrets_unreadable` when it cannot read that `.env`. Correct the file, then start a new run.

The prompt shows each file between `<file>` tags. A file that holds `</file>` itself gets a tag with part of its digest, so its text cannot end the block and pass for instructions.

Keep these limits in mind:

* Every process knows its own environment. `molly-core show` and the dashboard find a secret that only the environment of the run knew by its shape alone. The evidence is cleaned by the process that finishes the run, so resume a run with the same variables that it was started with.
* Only files named exactly `.env` are left out of a run. `.env.testing`, `.env.local` and other files with settings are copied, and `molly-core` does not read them. A real value in one of them is found by its shape alone, so keep real values out of them.
* `molly-core verify` without a run checks the revision that you name, with its `.env` if somebody committed one. A value in that file is found by its shape alone too.
* In JSON, only text is replaced. A secret that is made of digits only stays when it is a JSON number, such as a `timeout_s` in the task. The PHP side does the same.
* `diff_sha256` in `verdict.json` is the digest of the exact diff. A `candidate.diff` in which a secret was replaced has another digest.

## What to record on the ticket

For every run, `PASS` or not:

* the commit that the run worked on, `source_revision` in `verdict.json`, or where the clean copy came from. For a PHP project with a `revision`, also that its `vendor/` came from the folder, as the last line of `uncertainty` says;
* run id, verdict, attempts and failed attempts, model, prompt and completion tokens, wall time;
* the evidence path relative to the repository, and the `bundle.sha256` result;
* the verdict's blockers, if any, and what you changed in the task before running again;
* your own review of the diff, and any edits you made after the loop;
* `mode` and `self_test` of `isolation` in `verdict.json`, for example `macos-seatbelt` and `passed`, or `limited`.

## When direct coding is allowed

Code directly, and say which reason applies on the ticket, when:

| Reason | Gap that ends it |
| --- | --- |
| The tests start in another way than `cargo test`, or `vendor/bin/pest` and `vendor/bin/phpunit` with paths, for example with `php artisan test`. | None planned. Give the paths of the test files to Pest or PHPUnit. |
| The change needs more than one file, or a large file. | Bounded and multi-file edits (MME-9364). |
| The change touches `Cargo.toml`, `Cargo.lock`, `build.rs` or another manifest. | None planned. Build-control files stay human-authored. |
| The work is UI, browser, rendering or visual. | Browser and visual evidence in the verifier. |
| It needs cancellation, rollback or a long-running process. | MME-9526 and the cancellation acceptance on MME-9517. |
| Two task revisions in a row ended in `FAIL` and the diffs show the model cannot do it. | Better retrieval and models (MME-9525, MME-9365). |
| A security fix is needed immediately. | None. Still run it through the loop afterward if it fits, as a check. |

Falling back is not a failure. Record it, so the gap list stays accurate.

### Opt-in bounded edits

For an existing one-file change inside a known region, a pinned task may add:

```json
"bounded_edit": {
  "source_sha256": "<lowercase SHA-256 of the complete file at task.revision>",
  "first_line": 60,
  "last_line": 76
}
```

The range is inclusive and one-based. Use the shipped local Nemotron model in Ollama; this mode
requires lexical retrieval, no extra references, no model routing, and no atomic
dispatch. It shows only the pinned source excerpt, with an 80-line/4 KiB maximum
and the workflow context limit. The model returns one raw JSON literal replacement
using `molly.tier_zero.v1`; it cannot replace the entire file by declaring a new
file body. The exact anchor must be in the excerpt and unique across the complete
file. Invalid, ambiguous, stale, oversized, or unchanged proposals never reach
the normal apply path. The runner rebuilds the candidate in memory; normal write
scope, diff, and independent verification are unchanged. A task that omits
`bounded_edit`, or sets it to `null` or `true`, asks for exact find/replace edits.
A task that sets it to `false` asks for whole files
([reply formats](../rust/command-journal.md#reply-formats)).

A pinned bounded edit request asks Ollama for `options.num_predict` (4096 by default,
the tokens of the largest reply this mode accepts; set optional
`bounded_edit.max_output_tokens` to an integer from 128 through 1024),
`think: false`, and native JSON output via `format: "json"`. Both accepted models are
reasoning models, and thinking that a model does anyway counts against the limit, so an
answer that Ollama cuts off (`done_reason: "length"`) is asked again with twice the
limit, at most two times, above 1024 too. Strict parsing
still refuses incomplete or invalid replies. The local request intent records the requested controls without
the prompt or reasoning trace. Ollama's thinking controls vary by installed model;
the receipt proves the request, not whether thinking was disabled or what latency
the request will achieve. The reply in the journal keeps the `thinking` that Ollama
returned, if any. A warm-up asks for 1 token. Every other request gets its
`options.num_predict` from `MOLLY_OLLAMA_NUM_PREDICT`, or from the model without it:
no limit (`-1`) for a reasoning model and 16384 for a model that Ollama lists without
the `thinking` capability
([limit the output of Ollama](../providers.md#limit-the-output-of-ollama)). Those
requests set neither `think` nor `format`. An answer that stays cut off after the
retries ends the run `NOT_RUN` with `model_output_truncated`
([an answer that is cut off](../providers.md#an-answer-that-is-cut-off)).

An ordered private protocol can prepare writer context with
`molly_run::private_step3::compile_strict`. Call it only after the profile's
preceding receipts have been verified, then seal the resulting pack and explicitly
selected evidence IDs as the Step 3 output. The writer gate validates that protocol
output and creates a `WriterContext`; `run_private_writer` then passes the selected
framework, application and work evidence as read-only data to the existing bounded
writer. Its context digest is bound to the run and cannot change on resume. The
editable excerpt and protected independent verifier are unchanged. Private profiles,
protocol receipts and graph contents belong in a private workspace, never in the
repo or in Actions artifacts. A regular bounded task without the ordered gate is
not evidence that a private protocol ran.
