# The Swarf comment handoff

`molly-core swarf-handoff` takes a `sifrious.swarf-comment-handoff` v1 document from Swarf, decides whether Molly may act on it, and later checks the patch Molly returns. Every command prints a JSON document. The source is `crates/molly-core/src/swarf_handoff.rs` and the tests are `crates/molly-core/tests/swarf_handoff.rs`.

```shell
molly-core swarf-handoff intake --input handoff.json --workspace ~/code/eff \
    --before-screenshot before.png --state .molly/swarf --outbox .molly/outbox --bundle .molly/bundle

molly-core swarf-handoff verify-return --input handoff.json --patch patch.json --workspace ~/code/eff \
    --before-screenshot before.png --after-screenshot after.png \
    --state .molly/swarf --outbox .molly/outbox --bundle .molly/bundle

molly-core swarf-handoff verify-bundle --bundle .molly/bundle --state .molly/swarf
```

## Commands

```text
molly-core swarf-handoff intake --input <handoff.json> [--workspace <dir>] [--before-screenshot <png>]...
                                [--state <dir>] [--outbox <dir>] [--bundle <dir>] [--json]
molly-core swarf-handoff verify-return --input <handoff.json> --patch <patch.json> [--workspace <dir>]
                                [--before-screenshot <png>]... [--after-screenshot <png>]
                                [--state <dir>] [--outbox <dir>] [--bundle <dir>] [--json]
molly-core swarf-handoff interrupt|resume|cancel|retry --state <dir> --key <idempotency_key>
                                [--outbox <dir>] [--bundle <dir>] [--json]
molly-core swarf-handoff verify-bundle --bundle <dir> [--state <dir>] [--json]
```

The exit code is 0 for an accepted intake, an attach-only intake, a verified return, an allowed lifecycle change, and a valid bundle. The exit code is 1 for every refusal, a failed or unfinished verification, and an invalid bundle. The exit code is 2 for a usage error, which prints on stderr.

A refusal that produced no run record prints `status: refused`, `refusal_code` and `refusal_reason`. A refusal inside a run prints the whole `sifrious.swarf-execution-return` record.

## Intake

`intake` validates the handoff, then runs these gates in order. The first gate that fails refuses the intake.

1. Each `--before-screenshot` file must be a PNG whose sha256 is the `capture_digest` of a pin. Refusals: `missing_screenshot_artifact`, `invalid_screenshot_artifact`, `screenshot_digest_mismatch`.
2. A handoff with `explicit_dispatch=false` or `execution_mode=attach_only` returns `attached_only` and runs no further gate.
3. The grant must name `molly` or `merry_then_molly`, authorize writes, and list `allowed_files`. Each pin must have `source_revision` equal to `project.base_revision`, a confirmed scope of `usage` or `definition`, and a source candidate of that scope. Refusals: `executor_not_authorized`, `write_not_authorized`, `empty_allowed_files`, `stale_pin_revision`, `unresolved_write_scope`, `confirmed_scope_without_candidate`.
4. Every pin with `image_available=true` needs a verified before PNG. Pass `--before-screenshot` once per capture. Refusal: `missing_screenshot_artifact`.
5. `--workspace` must be the top level of a Git checkout whose `HEAD` is `project.base_revision`, each candidate file must have its pinned sha256, and `git status --porcelain --untracked-files=all` must print nothing. An untracked file, a staged file and a changed file that is not a candidate each make the workspace dirty. Refusals: `workspace_required`, `workspace_not_git_repository`, `workspace_revision_mismatch`, `missing_source_file`, `source_digest_mismatch`, `workspace_dirty`.

An accepted intake has status `not_run` and attempt 1.

`parse_handoff` refuses a handoff before any gate when a source candidate or an entry of `allowed_files` is a protected file (`swarf_protected_candidate`, `swarf_protected_overlap`), and when `idempotency_key` is not an opaque id (`swarf_invalid_id`).

## Protected files

No grant can allow these paths, and no patch may change them. The comparison ignores case.

- `app/Policies/`, `database/migrations/` and any `migrations` directory
- `app/Http/Middleware/`, `app/Http/Controllers/Auth/`, `app/Actions/Fortify/`, `app/Auth/`, `app/Security/`
- `config/auth.php`, `config/sanctum.php`, `config/fortify.php`, `config/session.php`, `config/cors.php`, `config/hashing.php`, `routes/auth.php`
- `app/Providers/AuthServiceProvider.php`, `app/Providers/FortifyServiceProvider.php`
- `.env` and `.env.*`, `.git/`, `.github/`
- every path in `grant.protected_files`
- the test oracle, which is every path a criterion's `check_command` names

## Idempotency

`--state <dir>` stores one record per `idempotency_key` in `<dir>/swarf-handoff/<key>.json`.

A key is letters, digits, `.`, `_`, `:` and `-`. The key starts with a letter or digit, holds no `..`, and does not end with a dot. `state_file` also refuses a path that would leave `<dir>/swarf-handoff`, and a state directory, `swarf-handoff` directory or state file that is a symbolic link (`invalid_idempotency_key`, `state_path_escape`). [Writing the sinks](#writing-the-sinks) describes the checks. A stored record whose `idempotency_key` differs from the key of its file, or whose receipt does not match its content, stops the command with `state_record_invalid`.

Each record carries `request_sha256`, the sha256 of the handoff with its object keys sorted. A second `intake` or a `verify-return` under an existing key with another `request_sha256` is refused with `idempotency_payload_mismatch` and changes nothing. A second `intake` with the same payload prints the stored record. The exit code of that replay is 1 when the stored status is `refused` or `failed`.

`intake` stores accepted runs only. A refused intake and an `attached_only` intake write the outbox event and the bundle, and no state, so the next intake under the same key is evaluated again. `verify-return` stores a refusal only for a run that `intake` accepted.

## Verify a returned patch

`verify-return` reads the handoff and a patch document:

```json
{
    "diff_text": "diff --git a/resources/views/notes/create.blade.php b/resources/views/notes/create.blade.php\n...",
    "touched_files": ["resources/views/notes/create.blade.php"],
    "criteria_results": [{"id": "crit-spacing", "status": "PASS", "evidence_digest": "<64 hex>"}],
    "before_capture_digest": "<64 hex>",
    "after_capture_digest": "<64 hex>",
    "repo_clean": true,
    "red_materialized": true,
    "latency_ms": 42
}
```

The gates run in this order.

1. The grant and pin gates of intake.
2. The before PNGs, as in intake. Without `--before-screenshot`, `verify-return` reads again the files that intake verified.
3. `--after-screenshot` needs a non-null `after_capture_digest`, must have that sha256, and must differ from every pin's `capture_digest`. Refusals: `missing_after_capture_digest`, `screenshot_digest_mismatch`, `after_screenshot_unchanged`.
4. The scope. `diff_paths` reads the changed paths from the `diff --git`, `---`, `+++`, `rename from`, `rename to`, `copy from` and `copy to` headers of `diff_text`. A protected path in the diff or in `touched_files` is `protected_file_edit`. A diff that cannot be read is `invalid_diff`, and a diff that changes no file is `empty_diff`. A path outside `allowed_files` is `out_of_scope_edit`. `touched_files` must list exactly the paths of the diff, or the refusal is `touched_files_mismatch`.
5. The evidence. Every pin with `image_available=true` needs its before PNG, and a handoff with such a pin needs `after_capture_digest` and an after PNG. `before_capture_digest` must be the first pin's `capture_digest`. Every `PASS` with an `evidence_digest` needs 64 lowercase hex characters. Refusals: `missing_screenshot_artifact`, `missing_after_capture_digest`, `before_capture_digest_mismatch`, `invalid_evidence_digest`.
6. The workspace gate of intake, except for the clean working tree: `verify-return` requires it only when the patch says `repo_clean=true`, and refuses a dirty workspace with `workspace_dirty`.
7. The criteria. Any `FAIL`, `repo_clean=false` or `red_materialized=false` gives `failed` with verdict `FAIL`. A criterion with no result, or a `PASS` with a null `evidence_digest`, gives `not_run` with verdict `NOT_RUN`. Otherwise the run is `verified` with verdict `PASS`.

`diff_text` must be `git diff` output with the `a/` and `b/` prefixes. `diff_paths` counts each hunk by its `@@` header, so a removed line that begins with `-- ` is not read as a file header, and a hunk header that claims more lines than follow is `invalid_diff`.

## Lifecycle

| Command | Allowed from | Result |
| --- | --- | --- |
| `interrupt` | `not_run` | `interrupted` |
| `resume` | `interrupted` | `not_run` |
| `retry` | `not_run`, `failed`, `refused` | `not_run` with the next attempt, or `refused` with `budget_exhausted` after `max_repairs` |
| `cancel` | `not_run`, `interrupted`, `failed`, `refused` | `cancelled` |
| `verify-return` | `not_run`, `failed`, `refused`, or no stored run | the verification result |

`verified` and `cancelled` are final. A command the status does not allow prints `invalid_lifecycle_transition`, or `run_cancelled` for a cancelled run, with `current_status` and `current_verdict`, and writes nothing.

A status and a verdict always agree. `verified` has `PASS`, `failed` has `FAIL`, `refused` has `FAIL` or `BLOCKED`, and every other status has `NOT_RUN`. `retry` removes the last attempt's patch, criteria results and after screenshot.

## Receipt and bundle

`seal` runs after the last change of every command, before the record is written anywhere. `seal` sets `verifier_receipt.transcript_sha256` to the sha256 of the `transcript.jsonl` bytes, sets `verifier_receipt.receipt_sha256` to the sha256 of the whole record with sorted keys, without `receipt_sha256` and `outbox_event`, and rebuilds `outbox_event` with a new `event_id`.

`--bundle <dir>` writes `result.json`, `transcript.jsonl`, `outbox-event.json` and `screenshots/<role>.png`. The roles are `before`, `after`, and `before-<n>` for the capture of pin number `n` when a handoff has more than one capture.

## Writing the sinks

`--state`, `--outbox` and `--bundle` are sinks. `finish` checks every path it is about to write before it writes the first one, so a refusal leaves the state record, the outbox and the bundle as they were. For each file it checks the sink root, each directory under the root on the way (`swarf-handoff/`, `screenshots/`), and the file itself, with `symlink_metadata`, which does not follow a link. A symbolic link, dangling or not, is refused, and so is a file where a directory belongs or the reverse. The refusal codes are `state_path_escape`, `outbox_path_escape` and `bundle_path_escape`. A trailing `/` on a sink path does not hide a link. Directories above the sink root are not checked, so a root under `/tmp` on macOS, where `/tmp` links to `/private/tmp`, works.

Each file is written to a new `<name>.tmp` beside it and renamed over the destination, so a rewrite of an existing regular file, such as a repeated intake or a lifecycle change, replaces it in one step. A screenshot already in the bundle is read only after the check, and a stale `screenshots/<role>.png` that is a link is refused instead of removed. `read_state` uses the same checks, so `interrupt`, `resume`, `cancel`, `retry`, `verify-return` and `verify-bundle --state` refuse a state directory that is a link.

`verify-bundle` prints a `molly.swarf_bundle_verification.v1` report with five checks, each `pass`, `fail` or `not_run`.

| Check | Passes when |
| --- | --- |
| `receipt` | `result.json` parses, its ids are valid, its status and verdict agree, and its transcript digest, receipt and outbox event match its content |
| `transcript` | the bytes of `transcript.jsonl` have the receipt's `transcript_sha256` |
| `outbox_event` | `outbox-event.json` equals the event in `result.json` |
| `screenshots` | each recorded screenshot is in `screenshots/` with its sha256 and size, and no other file is there |
| `state` | the record under `--state` equals `result.json` |

The report's `status` is `valid` and the exit code is 0 when no check fails. Without `--state`, the `state` check is `not_run`.

## Limitations

- The receipt is a sha256 with no key. `verify-bundle` detects a part of a bundle or a state record that was changed without recomputing the receipt. A writer who recomputes every digest produces a bundle that passes. Compare `receipt_sha256` with the copy in the outbox event Swarf received.
- `verify-return` does not apply `diff_text` or run the criteria. The scope decision covers the diff the caller returns, and the criteria results are the caller's claims with their evidence digests.
- The workspace must be at `project.base_revision` with the candidate files unchanged, so `verify-return` checks the base checkout and not a checkout with the patch applied.
- A handoff has one `after_capture_digest`, so one after PNG covers every pin.
- `git status` honors the ignore rules of the repository and of the user, so an ignored file does not make a workspace dirty.
- `project.tree_digest` is validated as 64 hex characters and is not compared with the workspace.
- The sink checks and the writes are separate system calls. A process that replaces a checked sink directory with a link between the check and the write is not detected, because the Rust standard library has no `openat`.
