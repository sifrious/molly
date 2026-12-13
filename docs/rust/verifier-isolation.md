# What `isolation: limited` means

> For maintainers. Applies to `molly-core verify` (MME-9523) and the loop that calls it (MME-9517). The open work for real OS isolation is MME-7375.

Every verdict says `isolation: limited`. On every OS, the verifier runs the task's commands (for example `cargo test --offline`) without an OS sandbox. A `PASS` means the checks below held and the protected tests ran and passed. It does not mean that the candidate code was contained.

## What the verifier enforces

Nothing runs until all of these hold:

1. The diff is not empty, and its base equals the frozen base.
2. The patch text has no symlink, gitlink, directory or unreadable mode line. Modes are parsed as octal, so `0120000` counts as a symlink. Binary patches are refused.
3. `git apply --numstat -z` reports only authorized paths. "Authorized" excludes path escapes, protected paths and build-control files: `build.rs`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain*`, `rustfmt.toml`, `clippy.toml` (also with a dot in front), anything under `.cargo/` or `.git*`, `.gitattributes`, `.gitmodules`, and other manifests. Build-control files are refused even when the task authorizes them. This reads git's view of the patch, so headerless or mixed-format sections are covered.
4. After applying, `git diff --cached --raw --no-renames -z` reports only authorized paths, each with mode 100644 or 100755. A walk of the whole tree finds no symlink and no other non-regular file, and no file that is neither in the base nor authorized. Ignored paths are included.
5. Every protected file is byte-identical to the base.

While commands run:

* The environment is cleared. Only `PATH`, `HOME`, `USER`, `LOGNAME`, `LANG`, `LC_ALL`, `TMPDIR`, `CARGO_HOME`, `RUSTUP_HOME` and `RUSTUP_TOOLCHAIN` pass through, plus `CARGO_TARGET_DIR` (a scratch directory), `CARGO_TERM_COLOR=never` and `CARGO_NET_OFFLINE=true`.
* The Git commands of the verifier itself get the environment without the variables that begin with `GIT_`, so a verification in a Git hook does not reach the repository of the hook. They read no settings from outside the repository and run no hook ([what stays](../operating/molly-first.md#2-export-a-clean-copy-of-the-repository)). They ignore replacements made with `git replace`, so the base is the commit that you name and not another one in its place. The verifier trusts the settings in the repository itself, in its `.git/config`. A filter that is defined there, and that `.gitattributes` names, is a program that Git starts outside the sandbox, and with `core.autocrlf = true` the verdict is `FAIL` with `protected_changed`. A run makes its own repository, so this matters only when you call `molly-core verify` on another one. Look at its `.git/config` first.
* `molly-core verify` on a repository that another user owns gives `NOT_RUN`, with `workspace_unavailable` and Git's own message about dubious ownership. That message suggests a `safe.directory` setting. It has no effect here, because the verifier does not read your settings. Verify a copy that belongs to you.
* Each command runs in its own process group. On timeout, and again after every command, the whole group is killed. If output pipes are still open 3 s after that, the result is `FAIL` with `process_escaped_group`.
* A `cargo test` command passes only when three things hold:
  * it exits 0;
  * every `test result:` line is `ok`;
  * libtest reports each `#[test]` from the protected files at the frozen base exactly once, as `ok`.

  Other runners get `REVIEW_REQUIRED` until their output is checked per test the same way.
* A [gate](#gates) passes when it exits 0.
* The whole output of a command goes through `molly-redaction`, using every secret-named variable in the verifier's environment. Local paths are then replaced: the workspace, the scratch directory, the temp directory and the home directory. Only then is the output cut to its last 4,000 bytes for `stdout_tail` and `stderr_tail`, so half of a secret cannot stay behind. `stdout_sha256` and `stderr_sha256` are the digests of what the command printed.

The model endpoint must be `http://` on a loopback address. Redirects are not followed. The message about a refused endpoint names the flag, `--ollama`, and not the URL, because a URL can hold a password.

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
| `cargo clippy` | `--workspace`, `--all-targets`, `--all-features`, `--no-default-features`, `--features` with a list, `--no-deps`, `--offline`, `--locked`, `-p` or `--package` with a name, `-j` with a number | nothing, or exactly `-D warnings` |

Write each word of the command as its own text, so `"-D", "warnings"` and not `"-D warnings"`. The lists are in `crates/molly-verify/src/runner.rs`. Any other option refuses the task, also one that would do no harm, because some look like a check and are none:

* `cargo fmt` without `--check`, `cargo fmt --check -- -- --check` and `cargo clippy --fix` write files. The tests after them would run on code that is not the candidate.
* `--version`, `--help`, and `--bins` in a crate without a binary exit 0 and check nothing.
* `-D` with the name of any other lint is refused, because clippy only warns about a name it does not know. With a typo such as `-D warning` it exits 0 and denies nothing. Deny single lints in `Cargo.toml`, under `[lints]`.
* `--config` sets an option of Cargo or rustfmt from the task. `disable_all_formatting=true` makes every code pass. Put settings into the repository. The verifier takes them from the frozen base, and a candidate cannot change them. For the same reason `-A`, `-W` and `--cap-lints` are not accepted. Allow a lint in `Cargo.toml` too.
* `cargo +nightly` picks a toolchain. The gates use the toolchain that the tests use: the one in `rust-toolchain.toml`, which a candidate cannot change, or the one in `RUSTUP_TOOLCHAIN`.

Keep these limits in mind:

* A candidate can write `#![allow(clippy::all)]` or `#[rustfmt::skip]` into its own file, and then the gate exits 0. Look for both when you read the diff.
* Without `-D warnings`, `cargo clippy` exits 0 when it has warnings, unless the repository denies them. Without `--workspace` it looks at the package in the root only, and with `-p` and the name of a dependency at none of your files.
* A gate sees the files as the commands before it left them, and a test can write files. Put the gates first.
* rustfmt reads the settings in your home directory when the repository has none.
* A gate whose tool is not installed gives `FAIL`, because `cargo` itself runs and exits with an error. The output in the verdict names the missing command.

## What it does not stop

The commands run as the invoking user. Code in an authorized file is compiled and run by the tests. Until MME-7375, that code can do the following:

* Read and write any file the user can. That includes `~/.ssh`, keychains, other repositories and the evidence directory, before or after the verdict is written. Verdicts and evidence are only as trustworthy as the account that holds them.
* Use the network. `CARGO_NET_OFFLINE` only stops cargo itself.
* Start processes that leave the process group, for example with `setsid` or a double fork, and outlive the timeout. The pipe check catches the ones that keep output open, but not ones that close it.
* Forge libtest output from inside the test process, by writing fake `test … ok` lines to stdout and exiting 0. Per-test confirmation stops the plain `exit(0)` route. It cannot stop code that imitates the harness on purpose.
* Read secrets that live outside the environment, in files the user can read, and print them. Redaction only knows environment values. `molly-core run` leaves the `.env` files out of its copy of the repository, but a command can still read the original by its path.

Linux gets the same treatment. No seccomp, namespace or container isolation is applied there either. Any Linux-specific security property stays unverified until it is run in an authorized Linux environment.

## Until there is a sandbox

Treat `PASS` as "the tests and scope checks held", not as "the code is safe to run". Run Molly only on repositories and tasks you would run `cargo test` on yourself, under an account that holds no credentials you are not willing to expose.
