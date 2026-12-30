# How the verifier contains the commands of a task

> For maintainers. Applies to `molly-core verify` (MME-9523) and the loop that calls it (MME-9517). MME-9798 closes writes to protected files on macOS. MME-9801 adds resource ceilings there. Linux commands use Bubblewrap with a required self-test.

The verifier runs the commands of a task, for example `cargo test --offline` or `vendor/bin/pest tests/Unit`, and these run the code of the candidate. On macOS each command runs in a sandbox made for that verification. The command has no network. It cannot read the home directory or Cargo credentials, write outside the verifier scratch directory, or change a protected file. Process, resident-memory, CPU, and file-size ceilings apply while it runs. The verifier kills every process left in the sandbox when the command ends. A self-test checks the sandbox before candidate code runs. A failed self-test gives `NOT_RUN`, and nothing of the candidate runs. Linux commands use the Bubblewrap sandbox described below. On other systems no command runs unless the developer sets `MOLLY_VERIFY_ALLOW_UNISOLATED=1`. That opt-out gives a `limited` verdict.

A `PASS` means that the checks below held and that the protected tests ran and passed. It does not mean that the code is safe to run. [What it does not stop](#what-it-does-not-stop) lists what stays open, in the sandbox too.

## The isolation in a verdict

Every `verdict.json` has an object `isolation`. This one is from a verification on macOS whose commands ran in the sandbox:

```json
"isolation": {
  "mode": "macos-seatbelt",
  "filesystem_read": "enforced",
  "filesystem_write": "enforced",
  "network": "enforced",
  "descendants": "sandbox-membership-sweep",
  "self_test": "passed",
  "limits": {
    "enforced": {
      "processes": {"maximum": 256, "method": "sandbox-membership watchdog", "poll_ms": 250},
      "memory_mb": {"maximum": 8192, "method": "resident-memory watchdog", "poll_ms": 250},
      "cpu_seconds_per_process": {"maximum": 600, "method": "RLIMIT_CPU"},
      "file_mb_per_process": {"maximum": 1024, "method": "RLIMIT_FSIZE"},
      "verdict_output_tail_bytes": 4000
    },
    "open": ["sandbox-exec is an interface that Apple marks as deprecated", "…"]
  }
}
```

| Where, and what happened | `mode` | `filesystem_read`, `filesystem_write`, `network` | `descendants` | `self_test` | Outcome |
| --- | --- | --- | --- | --- | --- |
| macOS, and the commands ran | `macos-seatbelt` | `enforced` | `sandbox-membership-sweep` | `passed` | Any |
| macOS, and the verification ended before the first command, for example with `out_of_scope` | `macos-seatbelt` | `not_applied` | `not_applied` | `not_run` | Never `PASS` |
| macOS, and the self-test failed | `macos-seatbelt` | `not_enforced` | `not_enforced` | `failed` | `NOT_RUN` with `isolation_unavailable` |
| Linux, and the commands ran | `linux-bubblewrap` | `enforced` | `pid-namespace` | `passed` | Any |
| `MOLLY_VERIFY_ALLOW_UNISOLATED=1` | `limited` | `not_enforced` | `process-group-only` | `not_run` | Any |

`limits.enforced` records the values applied to commands. `limits.open` lists what the mode does not stop. `reason` says why commands did not run in the sandbox. The second line of `uncertainty` says the same in one sentence, beginning with `isolation: macos-seatbelt`, `isolation: unavailable` or `isolation: limited`. A verdict without `isolation` comes from an older version that had no sandbox.

## The sandbox on macOS

Each command starts as `/usr/bin/sandbox-exec -p <profile> -D <name>=<path>… -- <command>`. `sandbox-exec` applies the profile to itself and then starts the command, so the command and every process that it starts are in the sandbox. None of them can leave it: macOS refuses a second profile, refuses to start a program with the setuid bit (`sudo`, `ps`, `crontab`, `at`), and `launchctl submit` fails. The paths are parameters of the profile, so a quote or a space in a path cannot change a rule. The code is in `crates/molly-verify/src/contain/`.

The verifier does not call `sandbox_init` itself between `fork` and `exec`. It has threads that read the output of the commands, and after a `fork` only calls that do not allocate are safe.

### The profile

The rules in the order of the profile. A later rule wins over an earlier one.

| Rule | Why |
| --- | --- |
| Everything is allowed first. | Compilers, PHP and the shell need many services of the system. The rules below take away what matters. |
| No reads below `/Users`, `/Volumes`, `/private/tmp`, `/private/var/tmp`, `/private/var/folders`, the home directory, the temp directory of the verifier and the given repository. | Keys, tokens, settings, other repositories and the evidence of other runs are there. |
| The metadata of each directory above a readable one stays readable, but not the list of its files. | Cargo and rustc look at each directory on the way to a file. |
| Reads of the scratch directory, `CARGO_HOME` and `RUSTUP_HOME`. | The workspace, the target directory, the registry cache and the toolchain are there. |
| No reads of `CARGO_HOME/credentials` or `CARGO_HOME/credentials.toml`. | Cargo can use cached crates without receiving a registry token. Both literal paths are denied even when the files do not exist when the profile is made. |
| No writes, except below the scratch directory, to `/dev/null` and to `/dev/fd/N`. | |
| No writes to the scratch directory itself, below its `repository` and below its `.containment`. | After a command, the verifier runs Git in `repository`, outside the sandbox. A hook or a `core.fsmonitor` written there would run without it. `.containment` holds the canaries of the sweep. |
| No reads, writes or `ioctl` of `/dev/tty` and `/dev/ttys*`. | With `TIOCSTI` a command could type into the terminal of the person who started Molly. |
| No network, outbound or inbound, also not to 127.0.0.1 or to a Unix socket. | |
| No `mach-lookup`. | No name lookup through `mDNSResponder`, so DNS cannot carry data out, and no other service of the system or of the session, such as the keychain. |
| No POSIX or System V IPC. | Shared memory and semaphores of other processes. |
| Signals only within the sandbox. | A command cannot stop the verifier or another program of the user. |
| No reads of the canary that denies. | The sweep tells the processes of this sandbox from all others by it. |
| No writes to each protected file or to its parent directory entries through the workspace root. Hard links and clones from a protected file are denied too. | This blocks writes, truncation, unlink and replacement, rename onto the path, rename swap, hard-link writes, clone replacement, and metadata changes. A command may still create another file inside those directories. |

Cargo needs no write to `CARGO_HOME` when every crate is in its cache, and no `mach-lookup` at all. A cold cache of `xcrun` prints `warning: output of xcrun while finding MacOSX.sdk` once, because `xcodebuild` cannot write its cache, and the build goes on.

### The environment

The environment is cleared as before, and `HOME` and `TMPDIR` are empty directories in the scratch directory, `home` and `tmp`. `CARGO_HOME` and `RUSTUP_HOME` keep the values that the verifier has, or `~/.cargo` and `~/.rustup` when it has none, so Cargo finds its cache and rustup finds the toolchain. Both can be read and not written, except that the two Cargo credential files cannot be read. Other files in `CARGO_HOME`, including registry caches, Git checkouts and `bin`, remain readable. `CARGO_TARGET_DIR` is in the scratch directory. The `env` field of each command records this setup.

### The self-test

Before the first command, the verifier starts a probe in the sandbox: `/bin/bash` with a short script. The probe tries to read the canary that the profile denies, to list the home directory, to write a file beside the scratch directory, and to connect to a port on 127.0.0.1 on which the verifier listens. Then it waits. The verifier checks that each attempt failed, that nothing reached the port, that no file was written, and that the sweep finds the probe as a process of the sandbox and kills it.

When one of these does not hold, or `sandbox-exec` is not there, no command runs. The verdict is `NOT_RUN`, `isolation.self_test` is `failed`, and the blocker says what failed:

```text
isolation_unavailable: the self-test of the sandbox failed: the probe said "probe: read-canary read-home wrote-outside connected"; a connection reached 127.0.0.1; the probe wrote outside the scratch directory; the probe was not found as a process of the sandbox
```

When `sandbox-exec` cannot start a command later, for example because macOS refuses the profile, the command gives `NOT_RUN` with `command_unavailable`, as a missing program does.

### The sweep

A process can leave the process group of its command, with `setsid` or a double fork, close its output and live on after the command. In the sandbox, the verifier finds such a process by what the sandbox lets it do, and not by its group. `sandbox_check` asks macOS whether a process may read a file. Two empty files in `.containment` have names with 32 random hex digits. The profile of this verification denies reading the first one and allows reading the second one. Only a profile that knows both names can tell them apart, so a process for which macOS answers deny and allow is in this sandbox. A process that has ended and was not reaped yet is denied both, and does not count.

After each command, when its process group has been killed, and again when the verification ends, the verifier sweeps:

1. It lists every process on the Mac and checks the ones that it has not checked before. A process cannot join the sandbox after it started, so a round takes a fraction of a millisecond.
2. It stops each process of the sandbox at once with `SIGSTOP`, so it cannot start another one. The verifier checks membership again before the kill. If the process id now belongs to a process outside the sandbox, it sends `SIGCONT` and leaves that process alone. Otherwise it sends `SIGKILL`.
3. A round that finds nothing is not the end, because a process that starts another one and ends, again and again, can be gone between the list and the check. The sweep ends after 20 rounds in a row without a process, and one more round that checks every process again. With nothing to kill this takes about 60 ms, on a Mac with 900 processes.
4. After 10 seconds it gives up.

The record of each command says what the sweep did:

```json
"sweep": {"killed_outside_group": 1, "killed_in_group": 0, "left_running": 0}
```

| What the sweep found | Verdict |
| --- | --- |
| It could not list the processes. | `NOT_RUN` with `isolation_unavailable` and the name of the command |
| A process of the sandbox still ran after 10 seconds. | `FAIL` with `process_escaped_sandbox` and the number of processes |
| It killed a process outside the process group of the command. | `FAIL` with `process_escaped_group` and the number of processes |

```text
process_escaped_group: sh probe.sh (1 process left the process group and had to be killed after the command)
```

### Resource ceilings

Four environment variables configure limits for sandboxed commands. Each takes a positive base-10 integer. Zero, text and values too large to convert to bytes make isolation unavailable, so no candidate command runs.

| Variable | Default | Enforcement |
| --- | --- | --- |
| `MOLLY_VERIFY_MAX_PROCESSES` | `256` | Every 250 ms the watchdog counts processes whose Seatbelt profile matches this verification. More than the limit kills the sandbox. |
| `MOLLY_VERIFY_MAX_MEMORY_MB` | `8192` | At the same poll, the watchdog sums resident bytes from `PROC_PIDTASKINFO`. More than the limit kills the sandbox. |
| `MOLLY_VERIFY_MAX_CPU_SECONDS` | `600` | `RLIMIT_CPU` applies to each process. |
| `MOLLY_VERIFY_MAX_FILE_MB` | `1024` | `RLIMIT_FSIZE` applies to each process and file. |

The process and memory watchdog uses sandbox membership instead of ancestry or process groups. A child that calls `setsid` still counts. When either watchdog ceiling is exceeded, the verifier sweeps the sandbox and records the observed process count or resident bytes. `SIGXCPU` and `SIGXFSZ`, including the exit codes a shell uses for them, identify the kernel limits. Each case gives `FAIL` with `resource_limit_exceeded`. That command record holds the limit, maximum, observed value, and unit. Ordinary command records omit sampled usage because those measurements vary between identical runs. The polling interval is in `isolation.limits`.

The defaults came from clean builds and local tests on macOS 27 on Apple Silicon. A fresh parallel `cargo build --offline -p molly-core` peaked at 39 processes and about 2.9 GiB when resident bytes were summed across the process tree. Pest 4.7.8 used 29 MiB for its version command, and the containment proof runs a real benign Pest suite under the defaults. The ceilings leave room for larger Rust and PHP test suites.

`RLIMIT_AS` and `RLIMIT_DATA` were not usable on this Mac. `setrlimit` returned `EINVAL` for both. They would also be a poor match for these tools. The measured Cargo build had a process with about 467 GiB of virtual address space while resident use stayed far lower. The watchdog therefore measures resident memory.

These are ceilings, not quotas for a whole verification. The watchdog can miss a process that starts and ends between polls. A fast process or memory spike can exceed its ceiling for up to about 250 ms before the sweep starts. The CPU limit is per process, so work split among short-lived processes can use more CPU. The file-size limit is per process and file. A command can fill the scratch directory with many smaller files until the volume itself refuses writes. Output pipes are read by the verifier and are not part of the sandbox resident-memory sum. `stdout_tail` and `stderr_tail` remain capped at 4,000 bytes in the verdict, but the verifier reads the complete output before making those tails.

### The opt-out

With `MOLLY_VERIFY_ALLOW_UNISOLATED=1` in the environment of `molly-core`, the commands run without the sandbox on macOS and Linux. This is for development on a Mac where the sandbox does not work. The verdict says `limited`, with the reason `MOLLY_VERIFY_ALLOW_UNISOLATED=1`, and the second part of [what it does not stop](#what-it-does-not-stop) applies. Any other value has no effect.

`MOLLY_VERIFY_SANDBOX_EXEC` names another program in place of `/usr/bin/sandbox-exec`, for the tests. The self-test decides about it as about the real one. It cannot tell a program that puts only the probe in the sandbox, so a verdict whose commands ran under another program names it in `isolation.sandbox_exec`, and says so in `limits.open`.

## The sandbox on Linux

`crates/molly-verify/src/contain/linux.rs` runs commands with `/usr/bin/bwrap`. Bubblewrap must support `--disable-userns`, which requires version 0.8.0 or later. The self-test refuses an older or incompatible installation before candidate code runs. `MOLLY_VERIFY_SANDBOX_EXEC` can name another executable, which must pass the same self-test.

Each command gets separate user, mount, PID, network, IPC and UTS namespaces. The filesystem starts empty. The verifier mounts system and tool paths read-only, gives the command a writable scratch directory, and protects the required test files. The command receives no capabilities and cannot create further user namespaces. The verifier checks that the PID namespace has no surviving processes after the command ends. Resource limits and any remaining limitations appear in the verdict.

Linux integration tests require a Linux host. The unit tests compile and check mount planning on macOS too.

## Tools outside the system paths

The sandbox denies reading `/Users`, the home directory and the temp directories, so a test runner that lives there cannot start. PHP from Laravel Herd is one: `~/Library/Application Support/Herd/bin/php`. A person names such directories in Molly's settings file, `settings.json` in the Molly home (`MOLLY_HOME`, else `~/.molly`):

```json
{"verifier": {"path_dirs": ["/Users/you/Library/Application Support/Herd/bin"]}}
```

`molly-core verify` reads the list when it starts, read only. The task, the workflow and the model cannot name a directory. Before any command runs, each entry must be an absolute path without `.` or `..`, a directory that exists, owned by root or by the user the verifier runs as, not writable by group or others, with no folder above it writable by group or others unless that folder is sticky (`/tmp`), not the root directory, not in or holding the workspace, the scratch directory, the given repository, the repository the run started from (`--origin`, which `molly-core run` passes), the state root (`--state`) or the temp directory, not holding the home directory, not a direct child of it (`~/tools`, `~/Library`, `~/.ssh`), and not under `~/.ssh`. Under the home folder only the programs directly in the folder are opened: regular files with an execute bit, and links to such a file in the same folder. No other file and no subfolder is opened, so naming `~/.config/gh` or a notes folder opens nothing else, and Herd's log and pid files beside its PHP stay denied. A folder there with no program is refused. Under `~/Library` the folder must also be named `bin`. The first entry that fails stops the verification with `NOT_RUN` and `path_dirs_refused: <entry>: <why>`. The profile allows reading the directories that pass (under the home folder, only their programs), which also lets their programs run; every write outside the scratch directory stays denied. They come first on the commands' `PATH`, and the verdict lists them in the check `path_dirs` (home directory shown as `<home>`). With no entry, which is the default, nothing changes and the check is not there.

PHP's own `php.ini` under the home directory stays unreadable, so PHP runs with its built-in defaults.

The verifier's tests find `php` themselves: `MOLLY_TEST_PATH_DIRS` (directories split by `:`) when it is set, else the test process's own `PATH`. A test that needs `php` and finds none prints `skipped: php is not on this machine` and passes.

## What the verifier enforces

Nothing runs until all of these hold:

1. The diff is not empty, and its base equals the frozen base.
2. The patch text has no symlink, gitlink, directory or unreadable mode line. Modes are parsed as octal, so `0120000` counts as a symlink. Binary patches are refused.
3. `git apply --numstat -z` reports only authorized paths. "Authorized" excludes path escapes, protected paths and build-control files: `build.rs`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain*`, `rustfmt.toml`, `clippy.toml` (also with a dot in front), anything under `.cargo/` or `.git*`, `.gitattributes`, `.gitmodules`, and other manifests. For PHP these are `composer.json`, `composer.lock`, `phpunit.xml` (also with `.dist`), `pint.json`, `tests/Pest.php` and everything in the `vendor/` at the root. Build-control files are refused even when the task authorizes them. This reads git's view of the patch, so headerless or mixed-format sections are covered. No path comes from the text of the patch, which can name another file than the one that Git changes, and a file name can hold any characters. For a file that moves, Git names only the new place here. Item 4 sees the old one.
4. After applying, `git diff --cached --raw --no-renames -z` reports only authorized paths, each with mode 100644 or 100755. A walk of the whole tree finds no symlink and no other non-regular file, and no file that is neither in the base nor authorized. Ignored paths are included. A link that the base already has gives `NOT_RUN` with `symlink_in_base`, because the patch did not make it. The verifier does not work in a repository with links.
5. Every protected file is byte-identical to the base. On macOS the verifier then resolves each existing protected path in the scratch workspace and gives it to the Seatbelt profile. A required protected test that is missing stops before commands run. Files that did not exist at the frozen base are not added to the kernel list. Scope checks still prevent a candidate patch from adding a path covered by `protected`.

`FAIL` is about the candidate. An error of Git is not, so it gives `NOT_RUN`, and the blocker begins with the name of the step, for example `workspace_unavailable`, `git_apply` or `git_add`. This happens when Git is not there, when a signal ends it, when one command takes longer than 300 seconds, and when it cannot write a file. The verdict is `FAIL` with `does_not_apply` only when Git reads the patch and says no to it.

While commands run:

* The environment is cleared. Only `PATH`, `HOME`, `USER`, `LOGNAME`, `LANG`, `LC_ALL`, `TMPDIR`, `CARGO_HOME`, `RUSTUP_HOME` and `RUSTUP_TOOLCHAIN` pass through, plus `CARGO_TARGET_DIR` (a scratch directory), `CARGO_TERM_COLOR=never` and `CARGO_NET_OFFLINE=true`. A program from `vendor/bin/` gets an empty directory as its `HOME`. In the sandbox, every command gets empty directories as its `HOME` and `TMPDIR` ([the environment](#the-environment)).
* The Git commands of the verifier itself get the environment without the variables that begin with `GIT_`, so a verification in a Git hook does not reach the repository of the hook. They read no settings from outside the repository and run no hook ([what stays](../operating/molly-first.md#what-holds-for-both)). They ignore replacements made with `git replace`, so the base is the commit that you name and not another one in its place.
* The verifier works in a repository of its own, in its scratch directory. `git fetch` copies the frozen commit there, without its history, and computes the name of every object from its bytes. So a setting in the `.git/config` of the given repository starts no program and changes no verdict, and nothing is written there. A `.git/config` that Git cannot read gives `NOT_RUN` with `workspace_unavailable`, and so does an object that is missing or that has other bytes than its name says. In a partial clone, Git could ask the remote for a missing object, and the remote can be a program. Git 2.54 does not do that here. An older version may, and nobody has tried one. The verifier needs Git 2.29 or later. An older version does not know the options, so it gives `NOT_RUN` with `workspace_unavailable` and Git's `unknown option`, whatever the candidate is.
* A file that the base keeps in Git LFS is the pointer in the workspace, and not its content. A command that reads the content fails, and then the verdict is `FAIL` also for a right candidate. A run has the same limit when you give it a directory with pointers, so run `git lfs pull` before you copy it.
* `molly-core verify` on a repository that another user owns gives `NOT_RUN`, with `workspace_unavailable` and Git's own message about dubious ownership. That message suggests a `safe.directory` setting. It has no effect here, because the verifier does not read your settings. Verify a copy that belongs to you.
* Each command runs in its own process group. On timeout, and again after every command, the whole group is killed. If output pipes are still open 3 s after that, the result is `FAIL` with `process_escaped_group`. In the sandbox, the [sweep](#the-sweep) then kills every process that is left, also one that closed its output.
* The verifier looks at the protected files again after each command, and after `cargo test --no-run`. A command that changed one gives `FAIL` with `protected_changed` and the command, and when compiling changed one, the test programs do not run. This check still matters without Seatbelt. On macOS it also catches a verifier bug or an operation the measured profile rules missed.
* The `cargo test` commands of a task pass when every one of them exits 0 and every file that [has to run](#which-tests-have-to-run) was run as a whole by a test program in at least one of them ([tests with Cargo](#tests-with-cargo)).
* A `vendor/bin/pest` or `vendor/bin/phpunit` command passes when its report has every test that has to run as passed ([tests with Pest and PHPUnit](#tests-with-pest-and-phpunit)).
* Any other test command that exits 0 gets `REVIEW_REQUIRED`, because nobody can read what became of each test.
* A [gate](#gates) passes when it exits 0.
* The whole output of a command goes through `molly-redaction`, using every secret-named variable in the verifier's environment. Local paths are then replaced: the workspace, the scratch directory, the temp directory and the home directory. Only then is the output cut to its last 4,000 bytes for `stdout_tail` and `stderr_tail`, so half of a secret cannot stay behind. `stdout_sha256` and `stderr_sha256` are the digests of what the command printed.

The model endpoint must be `http://` on a loopback address. Redirects are not followed. The message about a refused endpoint names the flag, `--ollama`, and not the URL, because a URL can hold a password.

## Which tests have to run

The tests come from the files at the frozen base, and never from the candidate. A task says which files these are:

* With `required_tests`: every `.rs`, `.php` and `_test.go` file that one of its entries selects.
* Without it: every `.rs`, `.php` and `_test.go` file that an entry of `protected` selects.

The `cargo test` commands of a task confirm these tests together. Two commands with one half each pass, because a test that one command runs and passes counts for the run, also when the other command does not run it. A test that no command passes still ends in `FAIL`. A `vendor/bin/pest` or `vendor/bin/phpunit` command has to confirm all of its tests by itself ([tests with Pest and PHPUnit](#tests-with-pest-and-phpunit)), so two of them with one half each end in `FAIL`.

| The task and the base | Verdict |
| --- | --- |
| An entry of `required_tests` names a file that the base does not have, or a directory without a `.rs`, `.php` or `_test.go` file. | `NOT_RUN` with `required_test_missing` |
| `protected` names a test file that the base does not have. | `NOT_RUN` with `required_test_missing` |
| No entry of `protected` covers an entry of `required_tests`. | `NOT_RUN` with `required_test_not_protected` |
| `"required_tests": []` | At most `REVIEW_REQUIRED`, with `no_protected_tests_identified`. An empty list requires no test, and that is not the same as no list |
| The commands passed, and none of them runs the tests of a language that a required test file has. | `REVIEW_REQUIRED` with `required_tests_not_run` |
| The commands passed, and an entry of `required_tests` selects only files in which no test ran. | `REVIEW_REQUIRED` with `required_tests_not_run` |

`molly-core run` asks the first three before the model is asked, and refuses the third one when it reads the task.

Without `required_tests`, a missing file and a language that no command runs matter only for a test file: a `.rs` or `.php` file that is below a `tests/` directory or named `tests.rs`. A `Cargo.lock` that does not exist can be protected, so that nobody adds one. The path decides this, and not the text. So a helper such as `tests/TestCase.php` counts as a test file. With a PHP command in the task it does no harm. With `"protected": ["tests/**"]` and only `cargo test`, the verdict is `REVIEW_REQUIRED`:

```text
required_tests_not_run: tests/TestCase.php (no command runs the PHP tests)
```

Name the Rust tests in `required_tests` then, for example `["tests/arith.rs"]`.

A `PASS` names what it confirmed, in the check `commands`:

```json
{"commands": 1, "files": ["src/ops/tests.rs", "tests/arith.rs"], "protected_tests_confirmed": ["add_returns_the_sum", "ops::tests::adds"]}
```

`files` has every `.rs` file with a test that ran, and every `.php` file in which the program found a test. A Rust test in the list has its name with its module, as `cargo test` prints it, and a PHP class its name and the number of its tests.

Without `required_tests`, nobody says that a protected `.rs` file has no test. Compare `files` with what you expect.

## Tests with Cargo

A protected file cannot change. So a test program that has the file in it, that came to its end, and that left none of its tests out, ran every test of the file. It does not matter how the tests are written: `#[test]`, `#[tokio::test]` or a macro. The verifier finds out which source files are in which program before any code of the candidate runs:

1. Before the first command it asks `cargo metadata --no-deps --offline`. The answer says where the workspace of Cargo is, and which packages have code that runs while Cargo compiles.
2. It runs the command with `--no-run`. Cargo compiles and names the test programs, and the compiler writes a list of source files beside each one. When the code does not compile, this output is the output of the command.
3. It runs the command as it is. Each program prints how many tests it runs, the result of each one, and how many were left out.

The verdict shows one command. Both runs have the same environment, and they share its `timeout_s`.

A test belongs to a file when its name begins with the module of the file: `ops::tests::adds` is in `src/ops/tests.rs` or `src/ops/tests/mod.rs`. Tests with the same name in two files are two tests.

For each file that has to run, the first line of this table that is true decides. A file can be in more than one program, such as `tests/common/mod.rs`. Then one program that ran all of it is enough, as long as none of its tests was ignored.

| What happened to the file | Verdict |
| --- | --- |
| One of its tests has `#[ignore]`, or its program ended without its last line, for example because the candidate called `std::process::exit(0)`. | `FAIL` with `tests_not_confirmed` |
| No test program has the file in it, and its text has a test. | `FAIL` with `tests_not_confirmed` |
| The command chose only some tests of the program, and nobody can say that it chose all tests of the file. | `REVIEW_REQUIRED` with `tests_unknown` |
| Its text has a test, and no test ran under the name of its module, or one is missing and the file has a `#[cfg(…)]`. | `REVIEW_REQUIRED` with `tests_unknown` |
| Its tests ran and passed. | The file is confirmed |
| It has no test, like a helper. | It does not matter, unless an entry of `required_tests` selects it |

When nobody knows which tests ran, the verdict is `REVIEW_REQUIRED` with `tests_unknown`, and the blocker has the reason. This happens when a list is missing or cannot be read, with `cargo test --doc`, and with a program that has `harness = false`. It also happens when the task authorizes code that runs while Cargo compiles, because this code could write another list. That is a build script with another name than `build.rs`, and every file in the package of a procedural macro or in a package that such a macro or a build script uses.

With more than one `cargo test` command, the verifier combines what they say about each file. A file that one command passed is confirmed for the run. A file that no command passed ends in the verdict of the table, and the blocker names the tests that every answer names, for example `tests_not_confirmed: no cargo test command reported these protected tests as ok: adds_more`. A command whose test programs cannot be read still gives `REVIEW_REQUIRED` with `tests_unknown` by itself, because nobody can say what it ran.

Keep these points in mind when you write a task:

* To run the tests of one file, choose its program or its module: `cargo test --test arith`, or `cargo test --lib ops::tests::`. A word that is in the path of the module chooses every test of the file. The name of one test does not.
* After `--` the verifier understands words that choose tests, and the options `--nocapture`, `--no-capture`, `--show-output` and `--test-threads`. With any other option, such as `--skip` or `--exact`, nobody can say which tests were left out.
* A test that is ignored in the frozen base makes every candidate fail. Leave such a file out of `required_tests`.
* Write each short option of Cargo as a word of its own. With `-rm below/Cargo.toml` nobody knows the workspace, and the verdict is `REVIEW_REQUIRED`. `-r -m below/Cargo.toml` is fine.
* A module with another name than its file needs a review: `#[path = "deep/other.rs"] mod name;`. Give both the same name.
* The verifier also looks at the text of a file for signs of a test. This can only take a `PASS` away and never give one. The signs are an attribute with the word `test` before a function, and, in a file that has to run, a line that begins with the call of a macro. A test that has neither sign is missed when its file is in no test program. An entry in `required_tests` finds it.

## Tests with Go

`crates/molly-verify/src/go.rs` reads required test declarations from the frozen base. Before candidate code runs, `go list` identifies the selected packages and test files. The verifier then reads `go test -json` events and requires the protected tests and their packages to report success. A missing test cannot pass merely because the command exited with zero.

Module files, including `go.mod`, `go.sum`, `go.work` and `vendor/modules.txt`, remain protected. Candidate uses of `TestMain`, `testing.Main`, hidden exits or forged test-output markers require review. These checks detect known ways to bypass tests; the checks do not prove that arbitrary Go code is safe.

The verifier disables network module downloads and toolchain downloads. `GOMODCACHE` uses the existing module cache read-only. `GOCACHE` and `GOPATH` point inside scratch. `GOENV=off`, `GOFLAGS=-buildvcs=false`, `GOPROXY=off`, `GOSUMDB=off` and `GOTOOLCHAIN=local` keep command behavior independent of user settings and network services. `GOWORK` selects the workspace's `go.work`, or `off` when none exists.

## Tests with Pest and PHPUnit

Give the program and the paths of the tests, and nothing else:

```json
{"cmd": ["vendor/bin/pest", "tests/Unit"], "timeout_s": 300}
```

The paths are inside the repository. With an option, or with another way to start the program (`php vendor/bin/pest`, `composer test`, `php artisan test`), a run that exits 0 gets `REVIEW_REQUIRED` with `test_run_unconfirmed`. An option can change which tests run and what the report says.

The verifier prepares such a task before anything of the candidate runs:

1. It copies the `vendor/` of the repository into the workspace. Links, `.env` files and `.git` entries stay out, and the check `vendor` in the verdict names each one. A repository without a `vendor/` ends in `NOT_RUN` with `vendor_unavailable`. Run `composer install` there. A package that `vendor/composer/installed.json` names and that the copy does not have ends in `NOT_RUN` too, when the tests load it: through its `autoload`, a Laravel provider in `extra.laravel.providers`, or a line of `vendor/composer/autoload_files.php`. A link gives `linked_package_missing`, and a directory that is gone gives `vendor_unavailable`. Their absence says nothing about the candidate, so the verdict is not `FAIL`. A package that nothing loads is named in `packages_left_out` of the check `vendor`.
2. It checks out the frozen base a second time, in a directory that the candidate never touches. There it asks the program for the tests in the `.php` files that [have to run](#which-tests-have-to-run), with `--list-tests-xml`. The check `protected_tests` has the answer: the number of tests in each class. Each row of a dataset counts as a test.

For this question the program starts as its first line says, with `/usr/bin/env php`, and with one setting more: `auto_prepend_file` is a script in the scratch directory of the verifier. When the program ends, the script writes down which test classes the program has loaded. So a file that the `php.ini` of this machine loads first is not loaded here, and a `vendor/bin/pest` with another first line ends in `NOT_RUN` with `tests_not_listed`. The commands of the task start as you wrote them.

Then it runs the commands of the task with `--log-junit`, and compares the report with these numbers. The first line of this table that is true decides:

| Result of a command | Verdict |
| --- | --- |
| It exits with anything but 0, runs out of time or leaves a process behind. | `FAIL`, as for every command. When the report says which tests failed, the blocker names them |
| The report is missing, empty or cut off, or has an element that the verifier does not know. | `FAIL` with `report_unreadable` |
| A class of these files has no test in the report. | `FAIL` with `test_classes_missing` |
| Such a class has fewer tests than in the frozen base. | `FAIL` with `tests_missing` |
| A test of such a class failed, had an error, or was skipped. | `FAIL` with `tests_not_passed`, and the names of the tests |
| The output says that a test failed, and the report does not. | `FAIL` with `output_says_failed` |
| Such a class has more tests than in the frozen base. | `REVIEW_REQUIRED` with `more_tests_than_listed` |
| None of these. | The command is confirmed |

A blocker names ten tests at most, and says how many more there are.

A program runs one test class of a file and does not mention a second one, so a confirmed command can still leave tests out. When every command passed, the verifier compares the test classes that the program has loaded with those in its list:

| What the program has loaded | Verdict |
| --- | --- |
| A test class in one of these files that is not in the list. | `REVIEW_REQUIRED` with `required_tests_not_run`, and the name and the file of the class |
| Nobody knows, because the answer is missing or cannot be read, or does not say which file a class in the list is in. | `REVIEW_REQUIRED` with `test_classes_unknown` |

```text
required_tests_not_run: Tests\Unit\MoreTest in tests/Unit/TwoTest.php (vendor/bin/pest runs only one test class of a file)
```

This needs PHPUnit 12.5 or later, or Pest 4 or later. An older version does not know the options for the list. The task then ends in `NOT_RUN` with `tests_not_listed`, and the blocker has the end of what the program printed.

Keep these points in mind when you choose the tests that have to run:

* Choose files that have tests. Pest also takes a helper, a `tests/TestCase.php` or a file with datasets, and finds no test in it. An entry of `required_tests` in which no file has a test ends in `REVIEW_REQUIRED`. PHPUnit stops at a file without a test class, and the task ends in `NOT_RUN`. With PHPUnit, protect such a file and name the others in `required_tests`.
* The program loads every one of these files to find its tests. So do not choose PHP files that do something when they are loaded, such as scripts in `tests/Fixtures`. Protect them, and leave them out of `required_tests`.
* When a task authorizes a file in `tests/`, protect every other file that the tests use: `tests/TestCase.php`, helpers and shared datasets.
* Put one test class into a file. From a file with two, the program runs one and does not mention the other. The verifier names the class that is left out, and the task ends in `REVIEW_REQUIRED`. Helpers, abstract classes, traits and enums can stay next to a test class. Which class runs:
  * PHPUnit takes the first class whose name ends with the name of the file. From an `EndTest.php` with `FrontEndTest` and then `EndTest` it runs `FrontEndTest`.
  * Pest takes the last class below `TestCase`, also when that one has no test. When the file has a test with `it()` or `test()`, it runs no class at all.
* The verifier asks the program which test classes it has loaded. It does not see these cases:
  * Two files that get the same class from Pest, which drops characters such as `-` from the name of a file. Of `a-bTest.php` and `abTest.php` only the first one runs. An entry of `required_tests` that names the second file ends in `REVIEW_REQUIRED`.
  * A file without a test that a pattern selects together with others, or that only `protected` selects. It is not in `files` of the verdict.
  * An abstract class with tests, when no class below it runs.
  * A class that PHP never declares, for example in an `if` that is not true.
* Two PHP commands with one half of the tests each end in `FAIL` with `test_classes_missing`. Give all paths to one command.
* A test that is skipped or marked as `todo` never passes. When a file has one in the frozen base already, every candidate ends in `FAIL` with `tests_not_passed`. Leave such a file out of `required_tests`.
* A dataset that comes from the code under test is not protected. The verifier sees that the number of rows changed, and not that a row has other values. Write the rows into the test file.
* The program reports a class that is skipped as a whole in `setUpBeforeClass` with no test at all, so the verdict says `test_classes_missing`.

And these when you install the packages:

* Without a `revision` in the task, `molly-core run` refuses a directory with a `.git` in it, and a package that Composer installed from source has one. Install with `composer install --prefer-dist`. With a `revision` the `.git` stays out of the copy.
* Composer links a package from a `path` repository into `vendor/`, and a link is not copied. Install with `COMPOSER_MIRROR_PATH_REPOS=1`, so that Composer copies it. `molly-core run` refuses such a package before the model is asked, and `molly-core verify` before any command runs ([what a run checks before the model is asked](preflight.md)).
* Pest reads its plugins from `vendor/pest-plugins.json`. If the installed Pest distribution uses this cache and it is unavailable or lacks the hooks for `--ci` and `->only()`, the verifier reports `pest_plugin_cache_unavailable` and `NOT_RUN` before invoking Pest. With the locked dependencies already installed, run `COMPOSER_DISABLE_NETWORK=1 composer --no-interaction pest:dump-plugins` in the trusted checkout (not the candidate). Composer must allow the locked `pestphp/pest-plugin` package. Molly never runs this command for you or disables `--ci`.

## Gates

A gate is a command that only has to exit 0, such as `cargo fmt --check`. Give its entry in the task `"kind": "gate"`. An entry without a `kind` is a test command.

```json
"verification": [
  {"cmd": ["cargo", "fmt", "--all", "--check"], "timeout_s": 60, "kind": "gate"},
  {"cmd": ["cargo", "clippy", "--offline", "--workspace", "--all-targets", "--", "-D", "warnings"], "timeout_s": 900, "kind": "gate"},
  {"cmd": ["cargo", "test", "--offline"], "timeout_s": 900}
]
```

A gate never gives a `PASS`. It can only take one away.

| Commands of the task | Verdict |
| --- | --- |
| Every test command is confirmed and every gate exits 0. | `PASS` |
| A gate exits with anything but 0, runs out of time or leaves a process behind. | `FAIL`, with the end of its output in the verdict, like every command |
| All of them are gates, and all exit 0. | `REVIEW_REQUIRED` with `no_test_command` |
| A gate is not in the table below. | `NOT_RUN` with `gate_refused`. Nothing runs. `molly-core run` refuses such a task when it reads it, before it asks the model. |

The verifier accepts these gates, and these options:

| Gate | Options | After `--` |
| --- | --- | --- |
| `cargo fmt`, always with `--check` | `--all`, `--check`, `-p` or `--package` with a name | nothing, or exactly `--check` |
| `vendor/bin/pint`, always with `--test` | `--test`, and paths inside the repository | nothing |
| `cargo clippy` | `--workspace`, `--all-targets`, `--all-features`, `--no-default-features`, `--features` with a list, `--no-deps`, `--offline`, `--locked`, `-p` or `--package` with a name, `-j` with a number | nothing, or exactly `-D warnings` |

Write each word of the command as its own text, so `"-D", "warnings"` and not `"-D warnings"`. The lists are in `crates/molly-verify/src/runner.rs`. Any other option refuses the task, also one that would do no harm, because some look like a check and are none:

* `cargo fmt` without `--check`, `cargo fmt --check -- -- --check`, `cargo clippy --fix` and `vendor/bin/pint` without `--test` write files. The tests after them would run on code that is not the candidate.
* `--version`, `--help`, and `--bins` in a crate without a binary exit 0 and check nothing.
* `-D` with the name of any other lint is refused, because clippy only warns about a name it does not know. With a typo such as `-D warning` it exits 0 and denies nothing. Deny single lints in `Cargo.toml`, under `[lints]`.
* `vendor/bin/pint --preset empty` passes every code, and so does `--config` with a file that names this preset. Pint takes its rules from the `pint.json` of the frozen base.
* `--config` sets an option of Cargo or rustfmt from the task. `disable_all_formatting=true` makes every code pass. Put settings into the repository. The verifier takes them from the frozen base, and a candidate cannot change them. For the same reason `-A`, `-W` and `--cap-lints` are not accepted. Allow a lint in `Cargo.toml` too.
* `cargo +nightly` picks a toolchain. The gates use the toolchain that the tests use: the one in `rust-toolchain.toml`, which a candidate cannot change, or the one in `RUSTUP_TOOLCHAIN`.

Keep these limits in mind:

* A candidate can write `#![allow(clippy::all)]`, `#[rustfmt::skip]` or, for Pint, `// @php-cs-fixer-ignore array_syntax` into its own file, and then the gate exits 0. Look for them when you read the diff.
* Without `-D warnings`, `cargo clippy` exits 0 when it has warnings, unless the repository denies them. Without `--workspace` it looks at the package in the root only, and with `-p` and the name of a dependency at none of your files.
* `vendor/bin/pint --test` exits 0 for a directory without PHP files and for a file that is no PHP. Name the PHP files that the task changes.
* A gate sees the files as the commands before it left them, and a test can write files. Put the gates first.
* rustfmt reads the settings in your home directory when the repository has none. In the sandbox it cannot read them, so it uses its defaults.
* A gate whose tool is not installed gives `FAIL`, because `cargo` itself runs and exits with an error. The output in the verdict names the missing command.

## What it does not stop

Code in an authorized file is compiled and run by the tests. In the sandbox on macOS, that code can still do the following:

* Read system files, `RUSTUP_HOME`, other files in `CARGO_HOME`, and every directory outside the areas that the profile denies, such as `/opt/homebrew` or `/Library`. `CARGO_HOME/credentials` and `CARGO_HOME/credentials.toml` are denied. A secret kept in another readable path can end in command output, and redaction knows only environment values.
* See the other processes of the user: their arguments, with `sysctl` as `pgrep -f` does, and their open files and working directories, as `lsof` does, but not what is in those files. macOS gives a process the environment of no other process, also without the sandbox, but a password in the arguments of a program is readable. A rule about `process-info*` cannot stop this: macOS 27 ignores its `(target …)`, so it would also stop a process from looking at itself.
* Exceed the process or resident-memory ceiling briefly between watchdog polls. The other gaps in the resource controls are listed in [Resource ceilings](#resource-ceilings).
* Run until the sweep after its command when it stays below the ceilings, also when it left the process group. A descendant may change unprotected files in the workspace while tests run.
* Change unprotected files, new files and `target/`. The MME-9798 profile rules close the put-back attack against protected files on macOS. Direct writes, truncation, unlink and recreate, replacement rename, parent rename and symlink swap, hard-link writes, clone replacement, timestamp, mode, flags, xattr, and `renamex_np(RENAME_SWAP)` were denied in probes on macOS 27. Reopening a read-only descriptor through `/dev/fd` already failed before the new rules. `exchangedata` returned `ENOTSUP` outside the sandbox on the measured APFS volume, so that operation could not be tested there.
* Change the programs and the lists of the next `cargo test`. The list of a command is read before its programs run, but the programs of an earlier command can already write into the target directory.
* Forge the output of its own test program, by writing the line `test … ok` for each protected test and the last line with the right numbers, and exiting 0. `cargo test` has no result channel outside its stdout on stable Rust, so the verifier reads libtest's lines there, and the candidate runs in the same process. The verifier notices a plain `exit(0)`, other numbers, and the output of a program that does not exist. A line about a program in a warning of the compiler, for example with `#[deprecated(note = "…")]`, gives `REVIEW_REQUIRED`, also when the candidate brings a list of source files for it. A PASS whose diff adds a line (comments left out) with `process::exit`, `process::abort`, `libc::_exit`, `pcntl_exec`, `posix_kill`, `stdout`, the text of a result line (`test result:`, `... ok`, `passed; 0 failed`, `OK (`, `Tests:`, `<testsuite`), or `running ` before a number or `{`, gets `REVIEW_REQUIRED` with the check `output_forgery` and one blocker `output_forgery_suspect: <file>: <pattern>` each. So do output written through a file (`/dev/fd/1`, `/dev/fd/2`, `/dev/stdout`, `/dev/stderr`, `/proc/self/fd/`, `php://output`, `php://fd/`); exit or abort imported under another name (`exit as `, `abort as `, `process as `, or `process::{...}` naming `exit` or `abort`); the whole words `exit` and `die` before `(`, `;` or the line's end, except as a method call or in a declaration (`fn exit(`, `function exit(`); and text built from codes in a file whose added lines also call a write as a whole word (`print`, `println`, `echo`, `write`, `writeln`, `fwrite`, `puts`, `file_put_contents`, `dump`, ...): `chr(`, `hex2bin(`, `base64_decode(`, `pack(`, two or more `\xNN` or `\u{...}` escapes, or `from_utf8`, `as char`, `char::from` or `from_u32` on a line that lists three or more numbers. The diff is read by its structure: a file header counts only after `diff --git` and `---`, a hunk only for the lines its `@@` ranges count, and a diff the check cannot read is itself a suspect.

  **This check is a tripwire, not a proof.** It reads the words of the added lines and nothing else. These still pass it, and the reviewer has shown each: result text built at run time from pieces the list does not name (string concatenation, `format!` of numbers, `str_repeat`, `implode`, a lookup table), code or text read from a data file the candidate adds or already finds in the repository, a macro that expands to a write, a panic hook that exits, a signal the process raises, and a write through a name the candidate defines elsewhere. A PASS therefore says the test program reported success; the `pass_means` line of every PASS says so, and the person reads the diff.
* Forge the report of Pest or PHPUnit in the same way. The verifier chooses the report's path in its scratch folder, outside the workspace, reads it only as one regular file with one link, and compares the number of cases of each class with the list it made before the run. The path is in the arguments of the process, and the code under test runs in that process, so it can still write a report with the right numbers and then replace the process. `pcntl_exec`, `exit(` and `die(` in the diff send a PASS to a person; code that does the same by other means still gets a PASS.
* Change how Pest and PHPUnit judge a test. The code under test runs in their process, so it can define a class of PHPUnit before PHPUnit loads its own, and then every assertion passes. Look for `eval`, and for a namespace that is not one of the project, when you read the diff.
* Change the files in the workspace while a command runs, also `vendor/` and the tests. The list of the protected tests is safe from this, because it is made before. The commands after it see the changed files.
* Reach the evidence directory of the run, when it is outside the denied areas. Under the home directory or a temp directory the sandbox protects it.

The sandbox also has limits of its own:

* `sandbox-exec` and its profile language are marked as deprecated by Apple, and Apple does not document the language. A later macOS can change how a rule works. The self-test checks reads, writes, a connection to 127.0.0.1 and the sweep on each verification, but not each rule, such as `mach-lookup` or the rules about `/dev/tty`. `crates/molly-verify/tests/containment.rs` checks those on the Mac that runs the tests.
* Tests that need what the profile takes away fail in the sandbox: a test that runs `git` in the home directory, connects to a database or a server on 127.0.0.1, or needs a program that is installed under the home directory, such as PHP from Herd. A shell finds the next program in `PATH` then, for example `/opt/homebrew/bin/php`.
* The verifier itself runs outside the sandbox, and it reads files that the commands can write: the report of Pest or PHPUnit, the lists of source files that the compiler writes, and the list of loaded test classes. It follows links there. So a command can point such a file at a file that it cannot read itself. The verifier does not copy these files into the verdict, but a blocker about a report that it cannot read names an element or an entity of the file.
* `PASS` and `FAIL` mean the same as without the sandbox. The sandbox takes away ways to reach the machine. It does not make a forged result less likely to pass.
* Every `PASS` verdict carries the `uncertainty` line `pass_means: …`, and `molly-gate approve` shows the same before a person approves: a `PASS` means the test programs reported success, not that the code is correct.
* A repair prompt quotes the output of the failed command as data inside `<stdout>` and `<stderr>`, with every `<stdout`, `<stderr`, `<verification` and `<previous_attempt` tag in it escaped as `&lt;…`, so the output cannot close its part and write one of its own. The model still reads the text.

With the developer opt-out `MOLLY_VERIFY_ALLOW_UNISOLATED=1`, the commands run as the invoking user, and the code can also:

* Read and write any file the user can. That includes `~/.ssh`, keychains, other repositories and the evidence directory, before or after the verdict is written. Verdicts and evidence are only as trustworthy as the account that holds them.
* Use the network. `CARGO_NET_OFFLINE` only stops cargo itself.
* Start processes that leave the process group, for example with `setsid` or a double fork, and outlive the timeout. The pipe check catches the ones that keep output open, but not ones that close it.
* Read secrets that live outside the environment, in files the user can read, and print them. Redaction only knows environment values. `molly-core run` leaves the `.env` files out of its copy of the repository, but a command can still read the original by its path.

Two ways to a wrong `PASS` need no running code, so a sandbox does not stop them. Look for them when you read the diff:

* A macro in an authorized file makes the tests in a protected one, and the candidate changes it so that it makes fewer. The compiler knows only the tests that are left.
* The candidate takes a protected file out of its module and reads it as a text, with `include_str!`. The compiler still names the file among the sources. When the candidate also writes a test with the module and the name of a protected one, the file looks as if it ran.

One more way to a wrong `PASS` does not need the candidate. `vendor/` is not part of the frozen commit, so the verifier takes it from the repository that you give it, and its code runs with the tests. The verifier does not compare it with `composer.lock`. `molly-core run` does that before, for a task with a `revision`: it compares [the names, versions and references](../operating/molly-first.md#the-packages-of-a-php-project), but not the files. Give the verifier a repository whose `vendor/` comes from your own `composer install`.

Linux uses namespaces through Bubblewrap, without a seccomp filter. Linux integration tests in `crates/molly-verify/tests/containment_linux.rs` require a Linux host; a run on macOS does not verify those kernel protections.

## How to read a verdict

On macOS, check that `isolation.mode` is `macos-seatbelt`, `isolation.self_test` is `passed`, and `isolation.limits.enforced` has the values you expected. Treat `PASS` as "the tests and scope checks held, protected files could not be changed, and the code stayed below the recorded ceilings without reaching the home directory or network." It does not mean the code is safe. With `limited`, run Molly only on repositories and tasks you would run yourself, under an account that holds no credentials you are not willing to expose.
