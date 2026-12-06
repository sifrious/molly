# Native workspace parity ledger

> For maintainers planning MME-9403. Nothing here is needed to use Molly.

[`parity-ledger.json`](parity-ledger.json) records what Molly, Bloom, Rex and Solo each offer for the eleven capabilities a native workspace needs, and the source behind every statement. It is the inventory step of MME-9403 and an input to the cross-language inventory (MME-9295) that the architecture gate MME-9367 depends on. It starts no native code.

The ledger claims no parity. No capability lists a receipt, and nothing was run against Rex or Solo.

## Fields

| Field | Meaning |
| --- | --- |
| `observed_on` | The date the sources were read. No `doc` source or receipt may carry a later date. |
| `observing_host` | The machine the `installed` sources were read on. It is provenance for readers; no rule reads it. |
| `pins` | The `commit` each cited repository is read at, keyed by repository: `sifrious/molly` and `spatie/bloom`. |
| `products` | One entry per product: `id`, `license`, `license_sources`, `public_contract` and `contract_sources`, plus `license_gap` when the license is `unknown`. |
| `capabilities` | One entry per capability: `id`, `question`, `cells` with one cell per product id, and `receipts`. |

The test rejects any field this page does not define.

## Read a cell

A capability asks one question, often with several clauses, such as "start, stop and signal". A cell has a `status`:

| Status | Meaning |
| --- | --- |
| `exists` | Every clause of the question is shown by the cited sources. `scope` says how far each goes. |
| `missing` | The cited sources show the product lacks at least one clause. `scope` names it and says what the product has instead. |
| `unknown` | The sources show neither. `evidence_gap` names the clause they leave open. An `unknown` cell has no `scope` and no `tests`. |

Every cell, license and public contract lists `sources`. Each source has a `kind`:

| Kind | What it cites | Checked by the test |
| --- | --- | --- |
| `git` | A `path` in a pinned `repository`, at the pinned commit. | The path exists at that commit. |
| `git_absent` | A case-insensitive extended regular expression, `pattern`, and a `pathspec` in a pinned `repository`. | The pathspec matches at least one file at the pinned commit, and `git grep` finds no match in them. |
| `doc` | A public page or a file at a fixed commit on a public host, `url`, and the date it was read, `retrieved_on`. | Only the URL and the date. Pages change. |
| `installed` | A `command` run on the observing host, the `path` it read, and what it showed. | Only that the path is absolute. Installs change. |

`reading` says what the source was read to show, in plain words. It is not a verbatim quote.

A Molly cell that is `exists` or `missing` can list `tests`: Pest tests, by `file` and `name`, that exercise the capability in Molly itself. The test checks that each name is in its file at the pinned commit. These tests show what Molly does on its own; they are not parity evidence.

## Claim parity

There is no parity status to set. A capability claims parity with a product only through an entry in its `receipts`, and the test checks every entry:

| Field | Rule |
| --- | --- |
| `product` | The product Molly was compared with: `bloom`, `rex` or `solo`. |
| `revision` | The 40-character Molly commit the check ran at. |
| `command` | What was run. |
| `exit_code` | `0`. |
| `platform` | `darwin` or `linux`. |
| `executed_on` | A date on or before `observed_on`. |
| `output` | A file under `docs/native-workspace/receipts/<capability>/`, committed at `revision`. |
| `output_sha256` | The SHA-256 of `output` at `revision`, in lowercase hex. |

## Canonical form

The file is stored in one canonical form, so the same ledger always has the same bytes:

- Object keys are sorted.
- `products` and `capabilities` are sorted by `id`.
- Every other list (sources, tests and receipts) is sorted by the JSON encoding of its items.
- The file is encoded with `JSON_PRETTY_PRINT`, `JSON_UNESCAPED_SLASHES` and `JSON_UNESCAPED_UNICODE`, plus a trailing newline.

`parityLedgerCanonical()` in the test defines the order. When the test fails, its diff shows the expected bytes.

## Bloom pin

The Bloom citations are read at commit `01c9a49e` of public `spatie/bloom`. Molly's Bloom plugin is built against `1599f05f` ([Bloom](../bloom.md)). That commit is on a private fork, so public readers cannot resolve it. It is four commits after `01c9a49e`, and the first of those, `e686cce0`, adds the plugin host. Of the files the ledger cites, only `Package.swift` differs between the two commits: the fork adds the `BloomPluginAPI` library and keeps the SwiftTerm dependency as it is.

## Check the ledger

```bash
vendor/bin/pest tests/Feature/NativeWorkspaceParityLedgerTest.php
```

The rule checks read only the ledger. The git checks need the pinned commit in a local checkout. In a shallow clone, or a copy without `.git`, the Molly commit is missing, so those tests are skipped and say why while the rule checks still run.

The Bloom citations need a Bloom checkout that contains `01c9a49e`. A checkout of the fork at `1599f05f` contains it. Point `BLOOM_ROOT` at it, the same variable the plugin build uses. Without it, the Bloom test is skipped and says why:

```bash
BLOOM_ROOT=/path/to/bloom vendor/bin/pest tests/Feature/NativeWorkspaceParityLedgerTest.php
```

The test fails on a field this page does not define, a cell without sources, an `unknown` cell without an evidence gap, a receipt that breaks a rule above, a cited path missing at its commit, an absence whose pattern matches or whose pathspec matches no file, a Molly test name that is not in its file, and a file that is not in canonical form.

## Pilot proposal

Status: not done. This change adds no Rust code.

### Where the pilot would live

The PTY and process supervision pilot belongs in the Rust process driver that MME-9307 plans for Wardrobe (`sifrious/dep-wardrobe`), compiled into the single runner executable that MME-9311 plans, with Logres (MME-9310) holding leases. Reasons:

- MME-9307 already scopes a native process driver with ordered bytes, exit and signal events, cancellation and process tree cleanup. A second driver in Molly would be a second process authority (Tarpit A).
- MME-9403 asks to reuse Logres, Stacks, Wardrobe and the runner, and to build one executable with internal modules before separate crates or services (Tarpit E).
- MME-9367 assigns bounded execution and the native runner to Rust and forbids a second runner.

Molly's PHP `ManageWorker` stays the process authority for PHP installations. Bloom stays optional.

### Why it was not built here

- None of the candidate hosts has Rust today. `git ls-tree -r --name-only origin/main` lists no `Cargo.toml` in `sifrious/dep-logres`, `sifrious/dep-stacks`, `sifrious/dep-wardrobe` or `sifrious/burdgen`, whose runner is a PHP PHAR.
- Those packages declare `"license": "proprietary"` in `composer.json`. Molly is MIT and must not depend on a private package, so Molly cannot ship a native workspace that links them.
- MME-9307 and MME-9311 wait on the inventory and contract tickets MME-9295 and MME-9297. Starting the module ahead of them would be the parallel native rewrite that MME-9367 is meant to prevent.

### What the pilot would measure

Run each check with real processes on macOS arm64 and Linux, with no mocks. Molly's existing PHP tests are the baseline where one exists.

| Check | Passes when | Molly's PHP baseline |
| --- | --- | --- |
| Spawn | `tty` in the child prints a pseudo-terminal device | None. Molly allocates no PTY. |
| Resize | After a resize to 100 by 40, `stty size` in the child prints `40 100` | None |
| Signal | SIGINT and SIGTERM reach the whole process group, then SIGKILL after the timeout | `WorkerCommandTest`: SIGTERM, and SIGKILL after the timeout |
| Reaping | The exit status decodes to an exit code or a signal, and `ps -o stat=` shows no zombie | `OrphanProcessesTest` |
| Restart | A new pid under the same logical identity, with the old process group gone | `WorkerCommandTest`: restarts the worker with a new process |
| Stale pid | A recorded pid that now runs another command is never signalled | `WorkerCommandTest`: never signals a reused pid |
| Disconnect | When the client exits, the child keeps running or is cancelled, as the run recorded. A process that died is never reported as still running. | None |
| Worktree lock | A second writer in the same worktree is refused | `Workspace::exclusively` and `WORKSPACE_BUSY` |
| Sandbox | A write outside the allowed paths fails, and macOS reports its limits instead of running unconfined | Landlock on Linux; `molly:doctor` refusal on macOS |
| Bounded history | Output kept in a byte-capped buffer, redacted before it is stored | None. Solo documents 10,000 lines and 10 MiB per running process. |
| Footprint | Binary size, complete install size, idle RSS, startup time | Bundle sizes only, `du -sk` on the observing host on 2026-12-05: `Solo.app` 0.10.1 is 101,924 KiB, `Bloom Dev.app` at `1599f05f` is 86,472 KiB |
| Complexity | Lines of code, `cargo tree` dependency count, `unsafe` blocks | None |

The 20, 50 and 100 MB size targets stay hypotheses until the complete install is measured. Prefer a maintained PTY library or an external multiplexer to writing a terminal emulator, and pin its version and license in MME-9295.

### Open decisions

- Which repository and license hold the native process module, given that Molly is MIT and Wardrobe, Logres and Stacks are proprietary.
- Whether to install Rex on the observing host so its license and behavior can be read from the install rather than the public pages.
- Whether parity checks may drive Solo through its documented MCP tools. That needs Solo running, and the free tier limits managed processes.
