# Clever probes in Rust

`molly-core clever scan` runs the four Clever probes and writes the report file that `php artisan clever:scan` writes. The Rust code is in `crates/molly-complexity`, and the command is in `crates/molly-core/src/clever_cli.rs`. Each Rust type ports one PHP class in `src/Complexity`.

Clever records measurements. It never combines them into a score, and neither does the Rust port.

## Run a scan

```bash
molly-core clever scan --enable --root /path/to/app
```

This runs the probes in the order the PHP config registers them, overwrites `/path/to/app/storage/molly/complexity/report.json`, and prints the probe results. Add `--json` to print the report document as JSON, as `clever:scan --json` does.

The single-probe commands run one probe and merge its section into the existing report, as the PHP commands do:

| Command | PHP command | Report key |
| --- | --- | --- |
| `molly-core clever owned-diff` | `clever:owned-diff` | `c1` |
| `molly-core clever welds` | `clever:welds` | `c2` |
| `molly-core clever lonely-files` | `clever:lonely-files` | `c3` |
| `molly-core clever hotspots` | `clever:hotspots` | `c4` |

With `--json`, a single-probe command prints that probe's result object.

Exit codes match PHP. A probe with the `error` status exits 1. A `skipped` probe exits 0. A command without `--enable`, or one that cannot write the report, exits 1. A usage error exits 2.

## The enable flag

`Clever::enabled()` in PHP refuses to run in `production`, and runs in `local` and `testing` unless `molly-complexity.enabled` is false. That is a decision of the PHP host. The Rust command has no environment to read, so it measures only when you pass `--enable`. Without it, the command prints `Clever measurements are disabled. Pass --enable to measure.` on stderr, writes nothing, and exits 1.

## Flags

Every flag has the PHP config key it replaces. Defaults are the values in `config/molly-complexity.php`.

| Flag | Config key | Default |
| --- | --- | --- |
| `--root <dir>` | `molly-complexity.root` | The current directory |
| `--report <file>` | `molly-complexity.report.path` | `<root>/storage/molly/complexity/report.json` |
| `--owned-path <path>` (repeat) | `owned_diff.paths` | `app`, `bootstrap`, `config`, `database`, `routes`, `resources/js` |
| `--owned-extension <ext>` (repeat) | `owned_diff.extensions` | `php`, `js`, `ts`, `jsx`, `tsx`, `vue`, `css`, `json` |
| `--weld-path <path>` (repeat) | `welds.paths` | `app` |
| `--facade <name>` (repeat) | `welds.facades` | none |
| `--max-sites <n>` | `welds.max_sites` | 200 |
| `--lonely-min-lines <n>` | `lonely.min_lines` | 30 |
| `--lonely-limit <n>` | `lonely.limit` | 10 |
| `--churn-since <date>` | `churn.since` | `24 months ago`. An empty value measures all history. |
| `--churn-limit <n>` | `churn.limit` | 20 |
| `--exclude <dir>` (repeat) | `exclude` | none |
| `--app-name <name>` | `app.name` | `Laravel` |
| `--environment <name>` | `app()->environment()` | `local` |
| `--package-version <version>` | Composer version of `sifrious/molly` | `unknown` |

A repeated list flag replaces the default list, and each value is one item. An empty value is the empty string, which `--owned-extension ''` uses to count files that have no extension.

`app_name`, `environment` and `package_version` come from the Laravel app and Composer in PHP. They are only labels in the report, so the Rust command takes them as flags. Pass the values your Laravel app reports when the two reports must match.

## What matches PHP

The port reproduces the PHP classes, including their edge cases:

- Git runs as a process with PHP's arguments (`git -c core.quotepath=off log --no-merges --relative ...`) and `GIT_OPTIONAL_LOCKS=0`. libgit2 is not used.
- A root without git history is a `skipped` result with PHP's reasons (`git binary not available`, `not a git repository (git rev-parse failed)`, `no commit history`). A probe that cannot run is never reported clean.
- Git output is handled as bytes. A path that is not valid UTF-8 and has no file on disk is counted as missing, as in PHP. A measured path that is not valid UTF-8 stops the command with `Malformed UTF-8 characters, possibly incorrectly encoded`, as PHP's `json_encode` does, and the existing report is left unchanged.
- Report keys are sorted with a port of `strnatcmp`. Report bytes come from `molly-phpjson` and equal `json_encode` with `JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE`, plus a trailing newline.
- `generated_at` is the current UTC time as `2026-12-23T13:14:56+00:00`. PHP prints the app timezone, which is `UTC` by default.

## Parity checks

PHP's own output is the oracle. The pieces:

| Path | What it is |
| --- | --- |
| `scripts/parity/clever-fixtures.sh <dir>` | Builds the fixture repositories: `normal`, `renamed`, `binary`, `empty-repo`, `not-a-repo`, `bare-dir`, `single-commit`, `shallow`, `monorepo`, `non-utf8-path` and `unicode`. Author, committer and dates are fixed and no git configuration is read, so two runs give the same commit hashes. |
| `resources/parity/clever/scenarios.json` | 34 scenarios: a fixture, a config, and the commands to run in order against one report file. Some start from a seeded or corrupt report. One has Clever disabled. |
| `tests/Feature/CleverParityTest.php` | Runs each scenario through the real `clever:*` Artisan commands. With `CLEVER_PARITY_WRITE=1` it writes `resources/parity/clever/goldens/`. Without it, it checks that PHP still produces the goldens. |
| `crates/molly-complexity/tests/clever_parity.rs` | Runs the Rust library on the same fixtures and compares each report with the golden byte for byte and field by field. The failure message names the JSON path of each difference, and checks key order. |
| `crates/molly-core/tests/clever_parity.rs` | Runs the `molly-core` binary and compares stdout, the report file, and the exit code. |
| `scripts/parity/clever-strnatcmp.php` | Writes the `strnatcmp` corpus that `crates/molly-complexity/src/php_text.rs` is tested against. |

### What is normalized

Only `generated_at` (set to `1970-01-01T00:00:00+00:00`) and each `duration_ms` (set to `0`) are replaced before comparing. Every other byte, including key order, must match.

One more replacement happens on the PHP side only, when a golden is written. PHP reads `package_version` from the Composer metadata of the checkout, which is a branch name such as `dev-feat/mme-9510-rust-clever-probes`. The test first checks that PHP printed what `InstalledVersions::getPrettyVersion('sifrious/molly')` returns, and then stores the pinned value from `scenarios.json` (`0.0.0-parity`). The Rust tests pass the same value with `--package-version`, so the Rust output is compared without any replacement.

### Regenerate the goldens

Run this after any change under `src/Complexity`, `config/molly-complexity.php` or `src/Workspace/Directory.php`, or after editing `scenarios.json` or the fixture script:

```bash
CLEVER_PARITY_WRITE=1 vendor/bin/pest tests/Feature/CleverParityTest.php
cargo test -p molly-complexity -p molly-core
```

`goldens/manifest.json` records a SHA-256 of the PHP sources the goldens came from. The Pest test and the Rust test both fail when the sources changed and the goldens were not regenerated. Run the Pest command twice to confirm that the goldens do not change.

The fixtures need `bash` and `git`. They are built in a temporary directory outside every git work tree, because the `not-a-repo` fixture must not find a parent repository.

## Known limits

- The terminal output without `--json` is plain text, not Laravel Prompts. Its measurement rows come from a port of `MetricRows` and match PHP's rows, but the layout does not match byte for byte.
- A directory that cannot be opened fails the probe with the message PHP's `RecursiveDirectoryIterator` gives. The text of that message is not covered by a golden, because it names an absolute path.
- The report is written through a temporary file and a rename, as in PHP, but without PHP's `LOCK_EX` on the temporary file.
