# Seam conformance across languages

The controller and command seams each have one shared conformance contract, stored beside the bundled pack that runs it:

- `resources/seams/packs/laravel-framework/controllers/conformance.json` for catalogue row MME-6433, a stateless JSON controller
- `resources/seams/packs/laravel-framework/commands/conformance.json` for catalogue row MME-6444, a non-interactive command

Molly's PHP tests run each contract through the full seam plan and compare the result with the PHP record in the file. No Rust, Go or Java code has run: their records are `NOT_RUN` or `BLOCKED`, and the [coverage matrix](seams.md#coverage-matrix) refuses a pass or a failure from any of them.

## The conformance file

| Key | What it holds |
| --- | --- |
| `schema_version` | `1`. Molly refuses a file with any other version. |
| `source_guide_id` | The catalogue row the contract belongs to. It must match the pack's `source_guide_id`. |
| `decided_in` | The issue that recorded the contract, MME-9410. |
| `contract` | A complete pack contract, valid against the pack's `input.schema.json`. |
| `invariants` | The observable rules a variant can check, each with an `id` and a `statement`. |
| `variants` | One record per language variant, described below. |

`contract.cases` and `contract.negative_control.case_id` are the shared part. Every language runs the same cases: the controller case sends `GET /ready` and expects status 200 with exactly `{"ready": true}`, after a baseline that answers 404 because the route is missing. The command case runs `readiness:check` and expects exit 0 with the line `Ready`, after a baseline command that prints `Not ready` and exits 1. The other contract fields (`symbol`, `path`, `test_path`, `production_paths` and the negative control's `path`, `find` and `replace`) name the PHP fixture. Another language keeps the cases and the named case and supplies its own file, find and replace.

`tests/Support/SeamFixtures.php` reads both contracts from these files, so the seam tests, the PHP evidence and any later variant share one source.

## Variant records

| Field | Meaning |
| --- | --- |
| `id`, `language`, `framework` | The variant, such as `php:laravel-13:pest` or `rust:axum:tower`. A PHP ID names the major version of the installed `laravel/framework`, so the tests write a Laravel 14 result as `php:laravel-14:pest`. |
| `status` | `PASS` or `FAIL` for a variant that ran. `BLOCKED` when a toolchain or dependency is missing from the machine. `NOT_RUN` when nothing is missing from the machine but the variant was not run: the repository has no lane for it, as for Laravel 12, or running it was not approved, as for Rust. |
| `revision` | For an executed record: the pack ID, `pack_version`, `pack_sha256`, the `contract_sha256` it ran, the `invariants_sha256` of the file's invariant statements, the installed package versions and the PHP minor version, such as `8.4`. Otherwise null. |
| `command`, `exit_code` | The command that decided the status, the POST run of the protected test for PHP, and its exit code. |
| `artifact_sha256` | The SHA-256 of the generated protected test the person locked. |
| `invariants` | The invariant IDs the run proved. An invariant it does not list was not checked. For PHP they are derived, not typed: a test-level invariant counts only when the generated test makes its assertion (`assertStatus`, `assertExactJson`, `expectsOutput` and so on), `baseline-assertion-failure` only when PRE failed by assertion on missing behavior, and `targeted-sensitivity` only when the mutated copy failed the negative control's case. Every invariant a file declares must be on one of those lists in `tests/Support/SeamFixtures.php`, or on `SEAM_CONFORMANCE_UNASSERTED_INVARIANTS` with the reason nothing asserts it, as for `separate-process`. The derivation matches the assertion, not its value, so the statement is what says the value is exact; `invariants_sha256` makes a reworded statement stale. |
| `steps` | Each plan attempt in order: step, state, error code, RED classification, and every process it started with its command, exit code and failing tests. |
| `blocker` | Why a `BLOCKED` or `NOT_RUN` record did not run, with what was probed and when. |
| `limitation` | What the record does not prove. |

Commands replace the PHP binary with `php`, the workspace path with nothing, the JUnit file with `{junit}`, the directory of Pest after `--cache-directory` with `{pest}`, and the attempt ID in the baseline probe's file name with `{attempt}`. Timings and JUnit contents are left out, and PHP is recorded to its minor version, so the same contract, pack, installed packages and PHP minor produce the same record on every run. A PHP patch release changes nothing in the record.

## How Molly checks the records

`molly:seam coverage` adds each accepted record to the `evidence` list of its catalogue row and language. Recording evidence changes no disposition or verification state. The coverage checks refuse a whole file for its pack, under `unsupported_values`, when it is not a readable JSON object or its `contract`, `invariants` or `variants` do not have the shape above (`conformance_invalid`), or when its `schema_version` is not `1` (`conformance_schema_unsupported`). The rest of the coverage still runs. They refuse a record, and never use it, when:

| Reason | The record |
| --- | --- |
| `executed_without_adapter` | Says `PASS` or `FAIL` for a language or row without an executable bundled pack. Only PHP can run today. |
| `evidence_incomplete` | Says `PASS` or `FAIL` without a complete `revision`, a command, an exit code, an artifact digest, its steps and at least one invariant. |
| `revision_pack_mismatch`, `pack_version_mismatch` | Says `PASS` or `FAIL` with a `revision.pack` or `revision.pack_version` other than the bundled pack's. |
| `framework_version_mismatch` | Is an executed PHP record whose ID does not name the major version of its recorded `laravel/framework`, such as a 13.x result filed as `php:laravel-12:pest`. |
| `pass_exit_nonzero` | Says `PASS` with an exit code other than 0. |
| `steps_incomplete` | Says `PASS` without a passing attempt for every step in the pack's `plan.json`. |
| `blocker_required` | Says `BLOCKED` or `NOT_RUN` without a blocker. |
| `invariant_undefined` | Names an invariant the file does not define. |
| `language_unsupported`, `evidence_status_unsupported`, `field_missing`, `limitation_missing` | Has a value outside the supported set, or lacks a field. |

A repeated record ID is reported under `duplicate_ids`. A file whose `source_guide_id` is not the pack's row is drift (`conformance_row_mismatch`). An executed record whose `pack_sha256`, `contract_sha256` or `invariants_sha256` no longer matches the bundled pack, the file's contract or the file's invariants is kept, marked `stale`, and reported under `stale_evidence` as `pack_changed`, `contract_changed` or `invariants_changed`.

Coverage does not mark a record stale when the installed Laravel, Testbench, Pest or PHPUnit version or the PHP minor changes, because it reads only the bundled files. The lane rule below decides what `tests/Feature/SeamExecutionTest.php` does instead.

## Lanes

A lane is a Laravel major and a PHP minor, such as Laravel 13 on PHP 8.4. Each conformance file holds one executed PHP record, and its `id` and `revision.php` name the lane that recorded it. `composer.json` allows PHP `^8.3` and `illuminate/*` `^12.0|^13.0`, so the suite also runs on other lanes. The full-plan tests compare their fresh record by lane:

- On the recorded lane, the whole record must match, package versions included. A patch or minor release of Laravel, Testbench, Pest or PHPUnit therefore fails the test until the record is rewritten, and when nothing but package versions differ the failure lists them.
- On another lane, the test compares everything except the `id`, `revision.packages`, `revision.php` and each failing assertion's `message`. The installed Laravel and PHPUnit word those messages, so another lane may word them differently. The test still fails when an exit code, a step state, a RED classification, a failing test name, the generated test digest or a pack, contract or invariants digest differs.
- `tests/Feature/SeamCoverageTest.php` requires exactly one executed PHP record per file on every lane. Only on the recorded lane does it also require the record's ID and PHP minor to be this run's; elsewhere that test is skipped with the two lanes in its reason.

## Rewriting the PHP record

The two full-plan tests in `tests/Feature/SeamExecutionTest.php` rebuild the PHP record from their own run and fail when it differs from the file. After an intended change to the pack, the contract, the invariants, the test adapter or the installed packages, rewrite the record on the recorded lane, review the diff and run the file again without the flag:

```bash
MOLLY_UPDATE_SEAM_CONFORMANCE=1 vendor/bin/pest tests/Feature/SeamExecutionTest.php
git diff resources/seams/packs
vendor/bin/pest tests/Feature/SeamExecutionTest.php
```

The update run writes the record and then fails each test it rewrote, so a rewrite never counts as a passing run. Off the recorded lane, `MOLLY_UPDATE_SEAM_CONFORMANCE=1` writes nothing and fails, naming both lanes; only `MOLLY_UPDATE_SEAM_CONFORMANCE=move-lane` replaces the recorded lane's record with this run's.

## Current results

The records are the results; this page does not copy them. Read them in the two files, or on the coverage cells:

```bash
php artisan molly:seam coverage --seam=MME-6433 --json
php artisan molly:seam coverage --seam=MME-6444 --json
```

In the PHP records, the lock step appears twice: `REVIEW_REQUIRED` with `HUMAN_APPROVAL_REQUIRED` before approval, then `PASS` after the test itself approves the generated test through `LockProtectedTest`. No person reviews the generated test during the suite. A `BLOCKED` or `NOT_RUN` record's `blocker` says what was missing on the machine that recorded it, and when.

The PHP controller test runs in the test process through the HTTP kernel of an Orchestra Testbench application. It does not use a socket, and it does not assert the `Content-Type` header, so its record leaves out `json-content-type`. The PHP command test runs Artisan in the test process, so its record leaves out `separate-process`.

## Native variant designs

Molly's seam steps run Pest only. Each native variant below also needs a test adapter that renders its tests from the shared cases and step handlers that run its test command and read its results. None of that exists yet. The plan steps map the same way in every language:

- harness: build the program and its tests.
- PRE: run the generated tests on the baseline and require every case to fail by assertion, not by a compile or start-up error, then run a probe that asserts the `before` response.
- lock: a person runs `molly:lock-test --approve` on the generated test file's digest.
- POST: every case passes.
- sensitivity: copy the project, prove the copy passes, apply the reviewed find and replace once, and require the named case to fail by assertion.
- cleanup and handoff: remove the copy and acknowledge the digests, as for PHP.

| Variant | Library and harness | How each case runs |
| --- | --- | --- |
| Rust controller | `axum` Router with `tower`, `serde_json`, `cargo test --locked`, a pinned `rust-toolchain.toml` and `Cargo.lock` | The same `Router` the binary serves receives each request through `tower::ServiceExt::oneshot`: routing and layers, no socket. One test per case, generated from the contract. |
| Rust command | `clap` derive with a `readiness:check` subcommand, `cargo test --locked` | Each test starts the built binary through `CARGO_BIN_EXE_<name>` with `std::process::Command`, then checks the exit code and stdout lines. |
| Go controller | `net/http` `ServeMux` with method patterns, `net/http/httptest`, `go test`, a `go.mod` with `go` and `toolchain` lines | `httptest.NewServer` serves the mux on a loopback socket. One `t.Run` subtest per case. |
| Go command | The standard `flag` package, `go test` | `TestMain` builds the program once, and each subtest starts it with `os/exec` and reads `ExitCode()` and stdout. |
| Java controller | Spring MVC `@RestController`, JUnit 5, `MockMvc`, a Maven or Gradle wrapper with a pinned Spring version | One JUnit dynamic test per case. `MockMvc` dispatches through `DispatcherServlet` without a servlet container. A socket check needs a test on a random port. |
| Java command | A `main` method, JUnit 5 | One dynamic test per case starts the program with `ProcessBuilder` and checks `exitValue()` and stdout. |

## Laravel Rust and Laravel Go

These were evaluated from public documentation on 2026-12-05. Nothing was installed or run.

| | `laravel-rust` 0.4.0 | `go.laravel.com` v0.2.0 |
| --- | --- | --- |
| Release | crates.io, 2026-12-16, MIT, `rust_version` 1.99 | Go module proxy, 2026-12-04, tag `v0.2.0` of `laravel/go-framework` at `1e08ef38b3d1`, `go 1.27` in `go.mod` |
| Built on | Axum and Tokio | `net/http` |
| Controller tests | `#[laravel::test]` with `app.get(..)` through middleware, routing and handlers without binding a port, `assert_status`, `assert_exact_json`, `assert_header`, run by `cargo test` | `tests.New(t)` with `Get` or `Do(httptest.NewRequest(..))` through middleware, routing and handlers without starting a server, `AssertStatus`, `AssertExactJSON`, `AssertHeader`, run by `go test` |
| Command tests | `#[command("name")]` functions parse arguments with clap and return an exit status as `u8`. `app.command(..)` runs in the test process, with `assert_exit_code` and `assert_output_contains` | Command types declare options on a `flag.FlagSet` and return `console.Exit(n)` for a status. `client.Command(..)` runs in the test process, with `AssertExitCode` and `AssertOutputContains` |
| Gaps for these seams | The output assertion matches a substring, not an exact line. Commands run in the test process, not as a separate process | The same two gaps |

Both test clients can check `registered-route`, `exact-status`, `exact-json` and `json-content-type` for the controller seam. For the command seam, a test needs the captured output to check `output-line`, and the built binary to check `separate-process`. Neither framework runs a negative control; that stays Molly's sensitivity step. The Laravel Rust pages are unversioned and the Laravel Go pages are the `0.x` branch. Neither names a release, so behavior specific to `laravel-rust` 0.4.0 or `go.laravel.com` v0.2.0 is unconfirmed from the pages alone; the records' limitations say the same. The `laravel-rust` 0.4.0 crate source does contain `assert_exact_json` (`src/testing/response.rs`), and `assert_exit_code` and `assert_output_contains` (`src/testing/console.rs`), and its console documentation says `app.command` runs the command in the test's process.

Sources: [Laravel Rust testing](https://laravel.com/rust/docs/testing), [Laravel Rust console](https://laravel.com/rust/docs/console), [Laravel Rust installation](https://laravel.com/rust/docs/installation), [laravel-rust on crates.io](https://crates.io/crates/laravel-rust), [Laravel Rust changelog](https://github.com/laravel/rust-framework/blob/v0.4.0/CHANGELOG.md), [Laravel Go testing](https://laravel.com/go/docs/0.x/testing), [Laravel Go console](https://laravel.com/go/docs/0.x/console), [Laravel Go installation](https://laravel.com/go/docs/0.x/installation), [go.laravel.com v0.2.0 on the Go module proxy](https://proxy.golang.org/go.laravel.com/@v/v0.2.0.info).

## Limits

- One case per seam. Input-bearing requests, command options, validation failures and the `Content-Type` header are not in the shared contract yet.
- Only Laravel 13 on PHP 8.4 is recorded. The pack accepts `^12.0 || ^13.0`. Other lanes run the suite against the lane-free fields only.
- The PHP fixture is an Orchestra Testbench application, not a `laravel/laravel` skeleton.
- A `BLOCKED` or `NOT_RUN` record describes the machine that recorded it. It says nothing about whether the variant would pass.
