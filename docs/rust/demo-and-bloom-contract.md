# The demo task and the Bloom contract in Rust (MME-9515)

`molly-core demo` and `molly-core bloom-contract` do in the Rust binary what `php artisan molly:demo` and `php artisan molly:bloom-contract` do in Laravel. The PHP commands are unchanged and stay the documented path for a Laravel application with Molly installed: see [Getting started](../getting-started.md#run-the-demo-task) and [QuickStart: Molly with Bloom](../quickstart-bloom.md#bind-a-bloom-workspace).

From a committed Git checkout, with no PHP and no database:

```bash
molly-core demo
molly-core bloom-contract demo-greeting \
  --workspace-id=WORKSPACE_UUID \
  --branch=BRANCH \
  --base-sha=MERGE_BASE_SHA
```

`molly-core demo` writes the greeting files and saves the `demo-greeting` task in `.molly/tasks/demo-greeting.json`. `molly-core bloom-contract` reads that task, prints the `molly.task_contract.v1` contract, and writes it to `.molly/bloom-contract.json`, where Bloom reads it.

## molly-core demo

```text
molly-core demo [--workspace <dir>] [--target php|rust] [--json] [--render]
```

The command runs the checks of `MollyDemoCommand::handle` in the same order, and stops before it writes anything when one fails:

| Check | Error |
| --- | --- |
| `--workspace` (default: the current directory) is an existing directory | `WORKSPACE_INVALID` |
| `git` is an executable on `PATH` | `GIT_MISSING`, with the `PATH` it searched |
| The directory is in a Git work tree and not ignored by it | `WORKSPACE_NOT_GIT` |
| `HEAD` exists and holds files under the directory | `WORKSPACE_REVISION_MISSING`, with the `git add` and `git commit` commands to run |

Then it adds `.molly/` to `.gitignore` unless a line already names `.molly` or `.molly/`, writes the two task files when they do not exist, and saves the task when `.molly/tasks/demo-greeting.json` does not exist. A second run keeps the files and the task, and reports `"created": {"greeting": false, "test": false, "task": false}`.

`--target` chooses the project:

| `--target` | Molly may change | Protected test | Also written |
| --- | --- | --- | --- |
| `php` (default) | `app/Greeting.php` | `tests/Feature/GreetingTest.php` | Nothing. Both files are byte for byte the ones `molly:demo` writes. |
| `rust` | `greeting/src/lib.rs` | `greeting/tests/greeting.rs` | `greeting/Cargo.toml`, a crate with its own `[workspace]` table so it builds inside another Cargo workspace, and `greeting/.gitignore` |

In both targets the protected test fails until the greeting returns `Hello`. Run it with `vendor/bin/pest tests/Feature/GreetingTest.php` or `cargo test --manifest-path greeting/Cargo.toml`.

The saved task keeps the `molly_tasks` columns the contract export reads, under the same names: `id`, `nickname`, `prompt`, `workspace`, `paths`, `test_path`, `test_digest` (the SHA-256 of the protected test when the task was saved) and `allow_test_edits`. `molly-core demo` creates `.molly` and `.molly/tasks` with mode 0700 and the record with mode 0600.

Without `--json`, the command prints the four notes `molly:demo` prints, what it did (`Wrote` or `Kept` the files, `Saved` or `Found` the task), and the next steps. `--json` prints one document with the keys of the `molly:demo` payload: `status`, `task`, `task_id`, `prompt`, `allowed_write_paths`, `protected_paths`, `created` and `next`. The `next` commands are ones this binary and the scaffolded project can run, so they differ from the `php artisan` commands in the PHP payload.

`--render` adds a frame of the [terminal renderer](terminal-renderer.md) after the text: the demo steps as the `evidence-dag` scene, in ANSI on a terminal and plain text otherwise or when `NO_COLOR` is set. The events go to `.molly/demo-events.jsonl`, so `molly-core render --scene evidence-dag --events .molly/demo-events.jsonl` draws the same frame again. `--json` and `--render` cannot be combined.

## molly-core bloom-contract

```text
molly-core bloom-contract <task> --workspace-id <uuid> --branch <branch> --base-sha <sha>
               [--workspace <dir>] [--database <sqlite>] [--owner <owner>] [--name <name>]
               [--acceptance-test-id <uuid>] [--json]
```

`<task>` is a task name or ID, trimmed and lowercased as `Task::findByReference` does. The command looks for it in this order:

1. The application database: `--database`, else `DB_DATABASE`, else `<workspace>/database/database.sqlite` when that file exists. The command opens the database read-only, as `molly-core journal` does.
2. The standalone records in `<workspace>/.molly/tasks/`, by name or by `id`.

`--workspace` defaults to the current directory. A task found in neither place fails with `TASK_NOT_FOUND`.

The export follows `ExportBloomContract::handle`:

- A task without an approved test digest fails with `PROTECTED_TEST_MISSING`, and a task that allows test edits fails with `TEST_PROTECTED`.
- The request is the task prompt redacted as `SecretRedactor::text` redacts it, with the secrets of the process environment and of the task workspace's `.env`.
- The repository is `git`, `--owner` (default `local`), `--name` (default `workspace`), and the task workspace as its URL.
- The acceptance test ID is a new version 4 UUID, or `--acceptance-test-id` when a test needs a fixed one.
- The attempt budget is `loop.max_iterations` from the task's settings overrides, else `$MOLLY_HOME/settings.json`, else 3, cast to an integer as PHP's `(int)` casts it.
- The verifier policies, the local execution target (`Bloom selected the existing local workspace.`) and the three approvals are the PHP defaults.

`TaskContract::validated` applies the rules of the PHP constructor, and a failure prints the PHP message, such as `CONTRACT_FIELD_INVALID: bloom_workspace_id must be a UUID.` On success the command writes `<task workspace>/.molly/bloom-contract.json` through a private temporary file, with mode 0600 in a `.molly` folder created with mode 0700. A symbolic link at `.molly` or at the contract path fails with `WORKSPACE_PATH_ESCAPE`, and the command leaves the link's target as it was.

`--json` prints the contract on one line: the bytes of the file followed by a newline. Without `--json`, the command prints the three notes `molly:bloom-contract` prints (`Bloom workspace`, `Branch`, `Protected test`) and the contract with `JSON_PRETTY_PRINT`. A failure prints `{"status":"error","error":"CODE: message"}` with `--json`, and the message on stderr in both forms, redacted with the secrets of the process. The exit code is 0 for a contract, 1 for a refusal and 2 for a usage error.

## The contract port

`crates/molly-bloom` holds `TaskContract` and its parts (`RepositoryIdentity`, `AcceptanceTest`, `VerifierPolicyMap`, `ExecutionTargetRequest`, `ApprovalRequirements`) and the `JsonDocument` readers, with the PHP checks in the PHP order and the PHP messages. `TaskContract::to_json` writes the bytes of `JsonDocument::encode`. JSON text goes through `molly-phpjson`, so floats print as PHP prints them, `-0` reads as the integer 0, and an empty policy map prints as `[]`. The crate depends on `serde_json` and `molly-phpjson` only, and on no Burdgen package.

## Parity checks

| Test | What it compares |
| --- | --- |
| `crates/molly-bloom/tests/json_codec.rs`, `json_ids.rs`, `json_lists.rs`, `json_scalars.rs` | The `JsonDocument` readers against vectors generated from the PHP classes. |
| `crates/molly-bloom/tests/task_contract.rs` | 146 contract documents and exports, 115 of them invalid, against the answers of `tests/support/contract_oracle.php` recorded in `tests/fixtures/task_contract_cases.jsonl`. When `php` is on `PATH`, the test asks PHP again and fails if PHP's answer changed. |
| `crates/molly-bloom/tests/no_burdgen.rs` | No manifest, lock entry or Rust import in `crates/` names Burdgen, and `molly-bloom` does not mention it. |
| `crates/molly-core/tests/demo_cli.rs` | The PHP target files against the nowdocs in `src/Console/MollyDemoCommand.php`, the notes against `tests/Fixtures/tui/demo.txt`, the `.gitignore` rule against PHP's `preg_match` when `php` is on `PATH`, the refusals, the second run, the Rust target's RED and GREEN under `cargo test`, and `--render`. |
| `crates/molly-core/tests/bloom_contract.rs` | The written file and both outputs against the recorded PHP answer, and against the PHP classes when `php` is on `PATH`; a task from an application database with its request redacted; the guards; the Rust target refusal; and a linked contract path. |

The PHP oracle loads `src/Contracts` with a plain autoloader, so the live checks need `php` but not `vendor/`.

## Limits

- Bloom contracts accept only a protected Pest test under `tests/`, so `molly-core bloom-contract` refuses a `--target rust` demo task with `CONTRACT_FIELD_INVALID: acceptance_tests.path must be a PHP file under tests/.` and writes nothing. The Rust target is for the Terminal flow until the contract schema accepts other test runners.
- `molly-core demo` saves a standalone record, not a database row, so `php artisan molly:start demo-greeting` does not see a task saved by the Rust command. Run `php artisan molly:demo` in a Laravel application for the PHP flow.
- `molly-core demo` does not check that the workspace is a Laravel application, does not record the workspace binding, the context snapshot or the baseline that `CreateTask` saves, and does not write a lifecycle event.
- `TaskContract::from_json` reads JSON with PHP's parser rules. A number past the range of a float, which PHP reads as `INF`, becomes the largest finite float of its sign. No contract field accepts either value, so the result of a check is the same.
