# What `isolation: limited` means

> For maintainers. Applies to `molly-core verify` (MME-9523) and the loop that calls it (MME-9517). The open work for real OS isolation is MME-7375.

Every verdict says `isolation: limited`. On every OS, the verifier runs the task's commands (for example `cargo test --offline`) without an OS sandbox. A `PASS` means the checks below held and the protected tests ran and passed. It does not mean that the candidate code was contained.

## What the verifier enforces

Nothing runs until all of these hold:

1. The diff is not empty, and its base equals the frozen base.
2. The patch text has no symlink, gitlink, directory or unreadable mode line. Modes are parsed as octal, so `0120000` counts as a symlink. Binary patches are refused.
3. `git apply --numstat -z` reports only authorized paths. "Authorized" excludes path escapes, protected paths and build-control files: `build.rs`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain*`, anything under `.cargo/` or `.git*`, `.gitattributes`, `.gitmodules`, and other manifests. Build-control files are refused even when the task authorizes them. This reads git's view of the patch, so headerless or mixed-format sections are covered.
4. After applying, `git diff --cached --raw --no-renames -z` reports only authorized paths, each with mode 100644 or 100755. A walk of the whole tree finds no symlink and no other non-regular file, and no file that is neither in the base nor authorized. Ignored paths are included.
5. Every protected file is byte-identical to the base.

While commands run:

* The environment is cleared. Only `PATH`, `HOME`, `USER`, `LOGNAME`, `LANG`, `LC_ALL`, `TMPDIR`, `CARGO_HOME`, `RUSTUP_HOME` and `RUSTUP_TOOLCHAIN` pass through, plus `CARGO_TARGET_DIR` (a scratch directory), `CARGO_TERM_COLOR=never` and `CARGO_NET_OFFLINE=true`.
* Each command runs in its own process group. On timeout, and again after every command, the whole group is killed. If output pipes are still open 3 s after that, the result is `FAIL` with `process_escaped_group`.
* A `cargo test` command passes only when three things hold:
  * it exits 0;
  * every `test result:` line is `ok`;
  * libtest reports each `#[test]` from the protected files at the frozen base exactly once, as `ok`.

  Other runners get `REVIEW_REQUIRED` until their output is checked per test the same way.
* The whole output of a command goes through `molly-redaction`, using every secret-named variable in the verifier's environment. Local paths are then replaced: the workspace, the scratch directory, the temp directory and the home directory. Only then is the output cut to its last 4,000 bytes for `stdout_tail` and `stderr_tail`, so half of a secret cannot stay behind. `stdout_sha256` and `stderr_sha256` are the digests of what the command printed.

The model endpoint must be `http://` on a loopback address. Redirects are not followed. The message about a refused endpoint names the flag, `--ollama`, and not the URL, because a URL can hold a password.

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
