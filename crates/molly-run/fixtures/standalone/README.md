# Standalone Rust fixtures

Three atomic tasks for `molly-core run`, each a Rust crate with no dependencies that builds and tests with `cargo test --offline`:

| Fixture | The task | RED on the base |
| --- | --- | --- |
| `cli-option` | Add `--count <n>` to the `greet` command line, checked through the compiled binary's stdout and exit code. | `count_is_parsed_before_or_after_the_name`, `the_binary_prints_the_greeting_count_times_and_exits_0` |
| `optional-config` | Read an optional `[retry] attempts` setting, with a default when it is missing. | four tests of the missing, empty, supplied and bad value |
| `normalize-sort` | Trim, collapse, lowercase, dedupe and sort the lines of `data/names.txt`, checked by the SHA-256 of the output. | `normalize_trims_collapses_lowercases_dedupes_and_sorts`, `the_output_has_the_expected_digest_and_the_input_is_unchanged` |

Each directory has:

- `repo/`, the crate at its base. Only `src/lib.rs` is authorized.
- `task.json`, with `test_contract.protected_sha256` approving the protected files.
- `workflow.yaml`, with the `verification.red` stage.
- `reply.rs`, the reference contents of `src/lib.rs`. The scripted model sends the exact edit that turns the `src/lib.rs` of the base into this file.
- `fixture.json`, with the version and the expected RED and GREEN tests.

`fixture.json` carries the version. Change it with any file of the fixture, and update the approved digests in `task.json` when a protected file changes; `crates/molly-run/tests/standalone_suite.rs` checks that the approved digests are the files. Build output is never kept here: build with `CARGO_TARGET_DIR` outside the fixture.

[Atomic tasks](../../../../docs/rust/atomic-tasks.md) describes the lifecycle and the coverage suite that runs these fixtures.
