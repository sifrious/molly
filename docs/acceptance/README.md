# Acceptance

> For maintainers running MME-5885 machine acceptance. Nothing here is needed to use Molly.

Acceptance checks one immutable candidate against the frozen [`manifest.json`](manifest.json). Three steps produce a verdict: `bin/molly-candidate` builds the candidate, each check writes an evidence record, and `bin/molly-acceptance-gate` compares every record to the manifest and the candidate.

The gate only reads evidence. The gate does not run checks, so a record is only as good as the command that wrote it.

## Build a candidate

Build from a clean working tree. The builder refuses uncommitted changes and any commit git cannot resolve:

```bash
bin/molly-candidate bef10d0 0.2.0-RC1 --out ~/molly-acceptance/0.2.0-RC1
```

The output directory then holds two files:

- `sifrious-molly-<sha8>.zip`: `git archive` of the commit, so paths marked `export-ignore` in `.gitattributes` (tests, docs, `composer.lock`) are left out. The builder writes `"version"` and `extra.molly-candidate.commit` into `composer.json` so Composer can install the zip from an `artifact` repository.
- `candidate.json`: `commit`, `version`, `artifact`, `sha256`, `built_at`, and `builder` (script, host, PHP, zip, and git versions).

Building the same commit and version twice gives the same `sha256`. The builder sorts zip entries, sets every mtime to 1980-01-01 UTC, sets modes to 644 or 755, and drops zip extra fields (`zip -X -D`). `built_at` changes on every build and lives only in `candidate.json`, not in the zip.

Pass `--repo <dir>` to build from another checkout of the repository.

## Install the candidate

This is the supported unpublished verification path. Do not send an RC constraint or a development branch to `bin/molly-demo`. Public-release preflight intentionally cannot install an unpublished candidate.

Before installation, compare the zip's SHA-256 with `candidate.json` and confirm the recorded commit and version identify the intended candidate. Point a separate consumer application at that output directory as a Composer artifact repository:

```bash
composer config repositories.molly-candidate artifact ~/molly-acceptance/0.2.0-RC1
composer require --dev sifrious/molly:0.2.0-RC1
php artisan molly:project-init .
```

Use a consumer with a Git commit before initialization. Initialization recognizes the package only when Composer's installed record and autoload map both contain Molly. It then preserves the installed candidate without resolving a public release. A failed or partial artifact install must be repaired before initialization; `--no-composer` is not candidate verification. Preserve the candidate commit, artifact digest, and consumer lock digest with the evidence. This path does not tag, publish, accept the candidate, or lift MME-5341's hold on MME-5885.

## Release candidate 18

Release candidate 18 is commit `6bb6fb26` (`6bb6fb26788f94c766db059340e3b47e5212a49f`), version `0.2.0-RC18`. From a clean checkout:

```bash
bin/molly-candidate 6bb6fb26 0.2.0-RC18 --out ~/molly-acceptance/0.2.0-RC18
```

The zip is `sifrious-molly-6bb6fb26.zip`, 693,843 bytes, SHA-256 `c80fe219af360fdc83ae2a032ef04f8221157a8068af878f6e496e864756f820`. A build from this repository produced that checksum, and it matches the zip recorded on the Studio.

The Studio ran the native Bloom checks (M04, the desktop app screens) on that zip and recorded 16 of 16 passing, in one unattended pass, with `release_complete: true`. The comment says the CLI and MCP agreed on every check. The record is [pull request 130, comment 6161166682](https://github.com/sifrious/molly/pull/130#issuecomment-6161166682). The host was Bloom Dev.app at commit `1599f05f`, consumer `apps/m04-a`, task `m04-pest`, run `01a138b5-6f93-7315-8d06-d466f85166ea`.

That pass covers M04. The acceptance gate still has to be run for the other checks. `php artisan molly:verify` is described under [Verifier permissions](#verifier-permissions).

`bin/molly-demo` resolves the tagged `^0.2` release before it creates an app. A missing tag stops it with `MOLLY_RELEASE_UNAVAILABLE` and leaves the target unchanged. Install the zip in the consumer, then run `php artisan molly:project-init`. Initialization keeps the installed candidate.

## Run the documented examples

`bin/molly-doc-examples` is the runner for M01.2, "Documented examples run as written". It reads every `bash` fence in `README.md`, `docs/quickstart-standalone.md` and `docs/quickstart-bloom.md`. `docs/acceptance/examples.json` is the plan: the two commands that create a new Laravel 13 consumer, then one step for each documented command with the exit code the page promises.

```text
python3 bin/molly-doc-examples --check
python3 bin/molly-doc-examples --work <new directory> --set candidate=<candidate directory> --set version=<version> [--set model=<model>] [--allow <key>]
```

`--check` runs nothing. It exits 1 when a fenced command has no step, or when a step names a command the page no longer contains. Edit the page and the plan together.

`--work` runs the steps in plan order, each through `bash -c` without a terminal, inside the new directory. Composer's and Molly's global files stay in that directory. A step that has a `run` command executes the documented line with the reader's own values filled in, which is how the two "Install a prelaunch candidate" lines install the candidate named by `--set candidate` and `--set version`. The runner refuses a directory that exists, so a second attempt never overwrites the first.

`<work>/evidence/examples.jsonl` holds one record per step with the page, the line, the command that ran, the documented and the actual exit code, and `PASS`, `FAIL` or `NOT_RUN`. `<work>/evidence/examples.log` holds the run ID, the commit, the tool versions, and the full output of every command. The log names local paths.

| Exit | Meaning |
| --- | --- |
| 0 | Every step ran and exited as documented. |
| 1 | A step exited with a different code, or the consumer could not be created. |
| 2 | The arguments are wrong, the directory exists, or the pages and the plan disagree. |
| 3 | No step failed, and at least one step did not run. |

A step is `NOT_RUN`, with its reason in the record, in three cases:

- The plan marks it `not_run`. These are the public `^0.2` install lines, which wait for publication under MME-5341, the commands that need a `RUN_ID` or `TASK` printed by a completed run, and the Bloom plugin commands.
- It needs a value that no `--set` supplied: `candidate`, `version`, `model`, or `molly_core` (the path of a built `molly-core` binary).
- It needs a decision that no `--allow` granted: `model-download` for `molly:install-model`, `model-call` for `molly:start demo-greeting`, `docker` for the verifier image, and `cargo-build` for `cargo build --workspace`.

Limits: the runner compares exit codes only, so it does not read the output of a command. It records `molly:doctor` and `molly:start demo-greeting` as exit 1 on macOS, where the Linux sandbox is unavailable, and it never sets `MOLLY_SANDBOX_ALLOW_UNSAFE`. A run with `NOT_RUN` steps is incomplete evidence for M01.2, not a pass.

## Record evidence

Put evidence in one directory with an `index.json` at its root. Store each file under the subcase id, using the evidence name from the manifest. `M02.1` lists `install-l12.log, install-l13.log`, so both files go in `M02.1/`. A name ending in `/`, such as `M10.4`'s `molly-ui/`, is a directory and needs at least one file inside it:

```
evidence/
  index.json
  M02.1/install-l12.log
  M02.1/install-l13.log
  M10.4/molly-ui/dashboard.png
```

`index.json` holds one record per subcase. [`evidence-schema.json`](evidence-schema.json) defines the fields:

```json
{
  "schema": "molly.acceptance-evidence/1",
  "records": [
    {
      "subcase": "M06.6",
      "outcome": "PASS",
      "mode": "both",
      "candidate_sha": "bef10d0cce9bd39f51b94d719518c280dbbe0143",
      "artifact_sha256": "<candidate.json sha256>",
      "lock_sha256": "<shasum -a 256 composer.lock in the consumer>",
      "timestamp": "2026-09-28T14:02:11Z",
      "command": "vendor/bin/pest --log-junit green-junit.xml",
      "exit_code": 0,
      "counts": { "discovered": 12, "passed": 12, "failed": 0, "skipped": 0 },
      "files": [{ "path": "M06.6/green-junit.xml", "sha256": "<shasum -a 256>" }],
      "intervention": null,
      "protected_digest_expected": "<digest from lock.json>",
      "protected_digest_observed": "<digest after the run>"
    }
  ]
}
```

Set `counts` to `null` only when the check ran no tests. Set `intervention` to a sentence when a person had to step in; the gate reports it but does not reject it. Write `timestamp` after the check finishes, and compute every `sha256` after the file is final.

## Check the commands reference

`bin/molly-help-matrix` runs check `M01.1`. In the consumer application that holds the installed candidate, run:

```bash
php /path/to/molly/bin/molly-help-matrix --out ~/molly-acceptance/evidence/M01.1/help-matrix.json
```

The script reads every `molly:` and `clever:` name in [`docs/reference/commands.md`](../reference/commands.md), reads `php artisan list --format=json`, and runs `php artisan <command> --help` for each name in either list. `help-matrix.json` has one row per command with `documented`, `registered`, and `help_exit_code`, plus `documented_not_registered` and `registered_not_documented`. A failed `--help` row also carries `error`, the command's stderr.

The script exits `0` when both lists are equal and every `--help` exited `0`, `1` when they are not, and `2` when it cannot read the artisan file, the reference, or the command list. `--artisan <file>` names another artisan file and `--reference <file>` another reference. The script checks that `--help` exits `0`. It does not compare the options a command accepts with the options the reference lists.

## Check missing and invalid arguments

`bin/molly-args-matrix` runs check `M03.6`. In the consumer application that holds the installed candidate, run:

```bash
php /path/to/molly/bin/molly-args-matrix --state database/database.sqlite --state storage/molly --out ~/molly-acceptance/evidence/M03.6/args.jsonl
```

The script reads `php artisan list --format=json` and `php artisan <command> --help --format=json` for every `molly:` and `clever:` command, then calls each command with bad arguments:

| Case | Call | Runs for |
| --- | --- | --- |
| `unknown_option` | `--molly-args-matrix-unknown` | Every command. |
| `missing_argument` | No arguments | Commands with a required argument. |
| `surplus_argument` | One argument more than the command defines | Commands without an array argument. |

`args.jsonl` has one row per call with `command`, `case`, `arguments`, `exit_code`, `stderr`, `stdout_bytes`, `state_changed`, and `ok`. A row is `ok` when the call exited non-zero, wrote to stderr, and left every `--state` path unchanged. The script hashes each `--state` file with its `-wal` and `-journal` files, and every file under a `--state` directory, before and after each call.

The script exits `0` when every row is `ok`, `1` when a call exited `0`, wrote nothing to stderr, or changed a state path, and `2` when it cannot read the artisan file, a state path, the command list, or a command's definition. `--artisan <file>` names another artisan file. Without `--state`, each row records `"state_changed": null` and the run proves nothing about state. The script sends only arguments that Symfony's input parser rejects. It does not send a well-formed argument with an invalid value, such as an unknown task name or an out-of-range `--limit`; `tests/Feature/CommandDiagnosticsTest.php`, `tests/Feature/InvalidTaskInputTest.php`, and `tests/Feature/WorkerCommandTest.php` cover those per command.

## Check JSON output

`bin/molly-json-matrix` runs check `M05.4`. In the consumer application that holds the installed candidate, run:

```bash
php /path/to/molly/bin/molly-json-matrix --out ~/molly-acceptance/evidence/M05.4/schemas.json
```

The script reads `php artisan list --format=json` and `php artisan <command> --help --format=json` for every `molly:` and `clever:` command, then makes two kinds of call:

| Case | Call | Documented keys |
| --- | --- | --- |
| `invalid_arguments` | Every command that defines `--json`, with `--json --molly-json-matrix-unknown` | `status` and `error` |
| `documented` | Each command line in `docs/acceptance/json-calls.json`, with `--json` | The `keys` of that command line |

The unknown option makes each command print its error document without doing any work. `docs/acceptance/json-calls.json` lists the command lines whose keys [the commands reference](../reference/commands.md) names: `molly:status`, `molly:worker status`, `molly:settings`, and `molly:providers`. A key such as `tasks.scope` is the key `scope` of the object under `tasks`. `--calls <file>` names another calls file.

`schemas.json` has one row per call with `command`, `case`, `arguments`, `exit_code`, `stdout_bytes`, `stdout_sha256`, `json`, `keys`, `documented_keys`, `missing_keys`, `stderr`, and `ok`. A row is `ok` when stdout is one JSON object with nothing before or after it and the object has every documented key. `keys` lists the top-level keys the command printed. The script records the exit code and stderr and does not judge them.

The script exits `0` when every row is `ok` and `molly:check` is the only command without `--json`. It exits `1` when a call printed something else, a documented key is missing, or another command does not define `--json`, and `2` when it cannot read the artisan file, the calls file, the command list, or a command's definition. `--artisan <file>` names another artisan file.

The check does not cover the success document of a command outside the calls file, the types of the values, or commands that need a saved task or run.

## Run the wrong expected output control

`tests/Acceptance/WrongExpectedOutputControlTest.php` runs check `M11.3`. Run the test from a checkout of the candidate commit, since the zip leaves `tests` out:

```bash
MOLLY_NEG3_LOG=~/molly-acceptance/evidence/M11.3/neg-3.log vendor/bin/pest tests/Acceptance/WrongExpectedOutputControlTest.php
```

The test copies `src`, `tests`, and the Composer autoload files to a temporary folder, so the checkout stays unchanged. In the copy of `src/Actions/VerifyChanges.php`, the test removes the JUnit failure count from the condition that returns the reason `tests_failed`. The test then runs `fails when Pest exits successfully despite failing JUnit counts` from `tests/Feature/VerificationTest.php` in the copy. That run must exit `1` with one failed assertion that names the reason `false_green`, and no error. The test restores the file and runs the same command, which must exit `0`.

`MOLLY_NEG3_LOG` names the file that receives the log: the run ID, the commit, the PHP version, the fault, and each run's command, start and end time, exit code, `VerifyChanges.php` digest, and output. Without the variable, the test writes no log. The folder that holds the log must already exist.

Limits: the control introduces one fault and runs one test. A pass shows that this assertion reads the reason `VerifyChanges::handle()` returns. It does not measure how many other faults the suite would catch. The log records the checkout's `HEAD`, and the test does not check that the working tree is clean.

## Run the wrong candidate SHA control

The test `M11.8 rejects a wrong candidate commit for an artifact bin/molly-candidate built` in `tests/Acceptance/AcceptanceGateTest.php` runs check `M11.8`. Run the test from a checkout of the candidate commit, and name the `candidate.json` that `bin/molly-candidate` wrote:

```bash
MOLLY_NEG8_CANDIDATE=~/molly-acceptance/0.2.0-RC1/candidate.json \
MOLLY_NEG8_LOG=~/molly-acceptance/evidence/M11.8/neg-8.log \
vendor/bin/pest tests/Acceptance/AcceptanceGateTest.php --filter 'M11.8 rejects a wrong candidate commit'
```

The test copies `candidate.json` and the zip to a temporary folder and writes one passing record for every manifest subcase beside the copy, so the built candidate and the evidence directory stay unchanged. `bin/molly-acceptance-gate` must accept the copy with exit `0`. The test then writes another commit in three places, one at a time, and the gate must exit `1` each time with exactly these codes:

| Wrong commit in | Codes |
| --- | --- |
| `candidate.json` `commit` | `CANDIDATE_COMMIT_MISMATCH`, `CANDIDATE_SHA_MISMATCH` |
| `candidate_sha` of every record | `CANDIDATE_SHA_MISMATCH` |
| `candidate.json` `commit` and `candidate_sha` of every record | `CANDIDATE_COMMIT_MISMATCH` |

After each fault the test restores both files, and the gate must exit `0` again. Without `MOLLY_NEG8_CANDIDATE`, the test builds a candidate from a one-commit repository with `bin/molly-candidate`.

`MOLLY_NEG8_LOG` names the file that receives the log: the run ID, the time, the checkout's `HEAD`, the PHP version, the candidate, the wrong commit, the gate command, and each run's exit code, verdict, and codes. Without the variable, the test writes no log. The folder that holds the log must already exist.

Limits: the records are fixture records that pass, not the evidence of a real acceptance run, so the control shows that the gate ties records and `candidate.json` to the commit inside the zip, and nothing about the other subcases. The gate reads the commit from `composer.json` inside the zip and does not compare the zip's files with that commit in git. A rebuilt zip with another commit inside and a matching `candidate.json` `sha256` passes the commit check.

## Run the zero discovered tests control

`tests/Acceptance/AcceptanceGateTest.php` runs check `M11.9`. Run the tests from a checkout of the candidate commit, since the zip leaves `tests` out:

```bash
MOLLY_NEG9_LOG=~/molly-acceptance/evidence/M11.9/neg-9.log vendor/bin/pest tests/Acceptance/AcceptanceGateTest.php --filter 'M11.9'
```

The test `M11.9 a Pest run that discovers no tests is rejected, and the restored run is accepted` copies the package and `vendor` to a folder under `/tmp`, so the checkout stays unchanged. In the copy, the test runs `vendor/bin/pest --log-junit <file> tests/Unit/Verification` and stores the junit file as the `M11.9` suite run of a passing fixture evidence set. `bin/molly-acceptance-gate` must exit `0` with `ACCEPTED`.

The test then introduces three faults in turn: `tests/Unit/Verification/AttemptEvidenceTest.php` holds no test, the file name no longer ends in `Test.php`, and the file is removed. For each fault, Pest must print `No tests found.`, exit `0`, and write a junit file with no test case. The gate must exit `1` with `ZERO_TESTS` for `M11.9` twice: once while the record still reports the counts of the green run, and once with `counts.discovered` set to 0. The test restores the file, and the same Pest command and the gate must pass again.

`MOLLY_NEG9_LOG` names the file that receives the log: the run ID, the commit, the PHP version, the digests of `composer.lock`, the gate, and the manifest, and each Pest and gate run's command, start and end time, exit code, and result. Without the variable, the test writes no log. The folder that holds the log must already exist.

The other `M11.9` tests in the file edit fixture records without running Pest. They cover a record with `counts.discovered` of 0, a junit file with no test case in two shapes, an empty suite run listed beside a run that holds tests, a test-bearing record with `counts` of `null`, and the boundary of one discovered test, which the gate accepts.

Limits: the evidence set is a fixture, and only the `M11.9` suite run comes from a real Pest run. The control runs one test directory, not the full suite. Outside subcases that set `min_discovered`, the gate does not compare `counts.discovered` with the junit files, so a record may still report more tests than its junit files hold. A record that lists no junit file is checked on `counts` alone. The log records the checkout's `HEAD`, and the test does not check that the working tree is clean.

## Run the changed protected test control

`tests/Acceptance/AcceptanceGateTest.php` runs check `M11.10`. Run the tests from a checkout of the candidate commit, since the zip leaves `tests` out:

```bash
MOLLY_NEG10_LOG=~/molly-acceptance/evidence/M11.10/neg-10.log vendor/bin/pest tests/Acceptance/AcceptanceGateTest.php --filter 'M11.10'
```

The test `M11.10 a changed protected test is refused by the integrity check and the gate, and the restored test is accepted` copies the package and `vendor` to a folder under `/tmp`, so the checkout stays unchanged. The protected test is `tests/Unit/Verification/AttemptEvidenceTest.php` in the copy. A PHP process in the copy locks the file's digest with `Workspace::testDigest()` from the copy's `src/Workspace.php`, and the digest must equal the sha256 of the same file in the checkout. The test stores the locked and the observed digest in the `M11.10` record of a passing fixture evidence set. `bin/molly-acceptance-gate` must exit `0` with `ACCEPTED`.

The test then introduces three faults in turn: the file holds one test that always passes, the file ends with one more line feed, and the file is removed. For each fault, `Workspace::assertProtectedTestUnchanged()` must throw and the PHP process must exit `1`. The message starts with `PROTECTED_TEST_CHANGED:` for the two changed files and with `PROTECTED_TEST_MISSING:` for the removed file. Pest exits `0` on `tests/Unit/Verification` under all three faults, so a suite run alone does not show the change. The gate must exit `1`, and `PROTECTED_DIGEST_CHANGED` for `M11.10` must be the only rejection. The test restores the file, and the integrity check, the same Pest command, and the gate must pass again.

`MOLLY_NEG10_LOG` names the file that receives the log: the run ID, the commit, the PHP version, the digests of `composer.lock`, the gate, the manifest, and `src/Workspace.php`, and each integrity check, Pest, and gate run's command, start and end time, exit code, and result. Without the variable, the test writes no log. The folder that holds the log must already exist.

The manifest marks `M11.10` with `protected_digests: true`. The gate rejects an `M11.10` record that leaves out either digest. The other `M11.10` tests in the file edit fixture records: a different observed digest, a record without both digests or without one of them, and an observed digest that is `null`, upper case, or one character short. A record of a subcase without `protected_digests` may still leave both digests out.

Limits: the evidence set is a fixture, and only the two digests in the `M11.10` record come from the copy. The control calls the `Workspace` method that `RunTask` calls and does not start a Molly run. `tests/Feature/ProtectedTestTest.php` covers the run, with a fake writer. The gate compares the two digests a record reports and holds no protected test, so it cannot compute either digest. The log records the checkout's `HEAD`, and the test does not check that the working tree is clean.

## Declare skipped tests

A record may skip a test only when the manifest declared that skip before the run. Each key in `manifest.not_applicable` names the subcases it applies to in `applies_to` and the tests it excuses in `tests`, written as `tests/Feature/SandboxIsolationTest.php: lets the writer change only the allowed file`. A key whose skip is allowed only on some hosts also carries a `when` condition:

| Condition | Holds when |
| --- | --- |
| `os_family` | The run's `os_family` is in the list, such as `["Darwin"]`. |
| `php_below` | The run's `php` version is lower than the value, such as `"8.4"`. |

The gate reads each `.xml` file a record lists as a junit report when its root element is `testsuites` or `testsuite`. Every skipped test case must match a test named by a key that the record lists in `skip_reasons`, that the manifest declares for the subcase, and whose condition holds for that junit file. Give each junit file its environment in `test_runs`, using PHP's `PHP_OS_FAMILY` value and the PHP version the suite ran on:

```json
"skip_reasons": ["landlock-linux-only", "laravel-ai-pre-v1-fallback", "sqlite-competing-workers-php84"],
"test_runs": [
  { "junit": "M10.3/junit-macos.xml", "os_family": "Darwin", "php": "8.4.23" },
  { "junit": "M10.3/linux-8.3/junit.xml", "os_family": "Linux", "php": "8.3.35" }
]
```

A junit file without a `test_runs` entry has no environment, so only a key without a `when` condition can excuse its skips. A declared test matches the junit test case with the same file and name, the same name with Pest's `it ` prefix, and each dataset row of that test.

Where a key's `when` condition does not hold, its tests have to run. `container-image-absent` excuses the tests of `tests/Feature/ContainerIsolationTest.php` only on Linux, where Landlock is the sandbox. A run on macOS has to run them with Docker and the local image that `MOLLY_TEST_SANDBOX_CONTAINER` names; skipped there, they are an `UNDECLARED_SKIP`.

When `counts.skipped` is above 0, it must equal the number of skipped test cases in the record's junit files. A record whose counts tally checks rather than tests, such as a negative control that keeps the junit files of its suite runs, keeps `counts.skipped` at 0. The gate still checks each skipped test case in those junit files.

Where a manifest subcase sets `min_discovered`, the gate counts the test cases in the record's junit files instead of trusting `counts`. M10.3 sets 1111, the count of the 048ad82 baseline. Each junit file is one suite run of the candidate and must hold at least that many test cases. Every run must hold the same number, so a macOS run and a CI run of one candidate that disagree are rejected. `counts.discovered` must equal the total across the junit files. The gate checks one candidate and cannot see the previous one, so a count lower than the previous candidate's still needs a written reason from the person who records the run.

## Run the gate

```bash
bin/molly-acceptance-gate \
  --manifest docs/acceptance/manifest.json \
  --evidence ~/molly-acceptance/evidence \
  --candidate ~/molly-acceptance/0.2.0-RC1/candidate.json
```

The gate prints one row per criterion with accepted and mandatory subcase counts, then one line per rejection. Add `--json` to print the JSON report instead, or `--report gate.json` to also write the report to a file. The gate needs PHP 8.1 or later and no Composer packages, so it runs on a machine that holds only the candidate, the manifest, and the evidence. It reads junit files with PHP's `dom` extension, which PHP enables by default, and the candidate commit inside the zip with the `zip` extension. Without the `zip` extension the gate exits `2`.

| Exit | Meaning |
| --- | --- |
| 0 | Every mandatory subcase passed or carries a declared N/A. |
| 1 | At least one subcase or the candidate was rejected. |
| 2 | The manifest, candidate, or `index.json` could not be read. |

A criterion passes only when all of its mandatory subcases pass.

## Reason codes

Each rejected subcase lists every code that applies.

| Code | Rejected when |
| --- | --- |
| `MISSING_RECORD` | The subcase has no record. |
| `DUPLICATE_RECORD` | The subcase has more than one record. |
| `MALFORMED_RECORD` | A required field is missing or has the wrong type, a listed `.xml` file is not well-formed, or `test_runs` names a file the record does not list. |
| `INVALID_OUTCOME` | `outcome` is not `PASS`, `FAIL`, `BLOCKED`, or `UNVERIFIED`. |
| `NOT_PASSED` | `outcome` is valid but not `PASS`, and no N/A is declared. |
| `MODE_MISMATCH` | `mode` differs from the manifest. |
| `CANDIDATE_SHA_MISMATCH` | `candidate_sha` differs from `candidate.json` `commit`. |
| `ARTIFACT_SHA_MISMATCH` | `artifact_sha256` differs from `candidate.json` `sha256`. |
| `FILE_MISSING` | A listed file is absent, or a manifest evidence name is not listed. |
| `FILE_EMPTY` | Every listed file for a manifest evidence name holds no bytes. An empty file beside other evidence in the same directory is allowed. |
| `CHECKSUM_MISMATCH` | A file's sha256 differs from the record. |
| `UNSAFE_PATH` | A file path is absolute, uses `..`, or resolves outside the evidence directory. |
| `ZERO_TESTS` | `counts.discovered` is 0, or a junit file in the record holds no test case. Pest exits 0 and writes such a file when it finds no tests. |
| `COUNTS_INCONSISTENT` | `passed + failed + skipped` differs from `discovered`. |
| `FAILED_BUT_PASS` | `counts.failed` is above 0 and `outcome` is `PASS`. |
| `UNDECLARED_SKIP` | A skipped junit test case is not named by a `skip_reasons` key that `manifest.not_applicable` declares for this subcase and whose `when` condition holds for that junit file. Also rejected: `skip_reasons` names a key not declared for this subcase, or `counts.skipped` is higher than the number of skipped test cases in the record's junit files. |
| `SKIP_COUNT_MISMATCH` | `counts.skipped` is above 0 but lower than the number of skipped test cases in the record's junit files. |
| `BELOW_BASELINE` | The manifest subcase sets `min_discovered`, and a junit file in the record holds fewer test cases, or the record lists no junit file. |
| `DISCOVERY_MISMATCH` | The manifest subcase sets `min_discovered`, and the junit files in the record hold different numbers of test cases, or `counts.discovered` differs from their total. |
| `UNDECLARED_NOT_APPLICABLE` | `not_applicable` names a key that `manifest.not_applicable` does not declare for this subcase. |
| `STALE_EVIDENCE` | `timestamp` is earlier than `candidate.json` `built_at`. |
| `TIMED_OUT` | `timed_out` is true, or `duration_s` exceeds the manifest `timeout_s`. |
| `EXIT_CODE_MISMATCH` | `exit_code` differs from the manifest subcase's `expected_exit_code` (default 0), or the record claims a different expected exit. |
| `PROTECTED_DIGEST_CHANGED` | `protected_digest_observed` differs from `protected_digest_expected`, or one of the two is not a sha256 value. Also rejected: the manifest subcase sets `protected_digests`, and the record leaves a digest out. |
| `MALFORMED_CLAIMS` | The `claims.json` evidence of M01.5 is not JSON with schema `molly.acceptance-claims/1`, has no claims, or has a claim with no `id` or a repeated `id`. |
| `UNMAPPED_CLAIM` | A claim in `claims.json` has no entry in `tests` with a `file` and a `name`, and no entry in `subcases`. The detail names the claim. |
| `STALE_CLAIM` | A claim in `claims.json` lists a subcase the manifest does not have. |

Gate-level errors reject the whole run:

| Code | Rejected when |
| --- | --- |
| `CANDIDATE_ARTIFACT_MISSING` | The zip named in `candidate.json` is not next to it. |
| `CANDIDATE_ARTIFACT_MISMATCH` | The zip's sha256 differs from `candidate.json`. |
| `CANDIDATE_COMMIT_MISMATCH` | The commit that `bin/molly-candidate` wrote to `extra.molly-candidate.commit` in the zip's `composer.json` differs from `candidate.json` `commit`, or the zip holds no such commit. |
| `MALFORMED_INDEX` | `index.json` has the wrong `schema` or no `records` list. |
| `UNKNOWN_SUBCASE` | A record names a subcase the manifest does not have. |

## Verifier permissions

`php artisan molly:verify` is the M04 check runner. The gate still only reads evidence, and this command does not replace it or run the other stages.

Run `php artisan molly:journal --project` in the project before `molly:verify`. M04.8 compares `.molly/GLOSSARY.md` with the terms Molly knows, and only that command writes the file. Without it, M04.8 is `EVIDENCE_INCOMPLETE` with the code `GLOSSARY_NOT_OBSERVED`, also right after `molly:create`.

```bash
php artisan molly:journal --project
php artisan molly:verify
```

Screen Recording and Accessibility belong to the process that drives the Bloom UI. When either one is missing, a check that still needs that observation is `BLOCKED_VERIFIER_PERMISSION`. The M04 summary counts product failures, harness failures, and permission blocks separately, so those checks are not 16 Molly failures. `release_complete` stays false. A gate record for that check uses `BLOCKED`, not `FAIL`. `FAIL` is only `PRODUCT_FAIL`.

The command asks macOS to show its normal permission dialog and can open the Screen Recording or Accessibility pane. It does not write the TCC database, and `permission_granted_by_cli` is true only when a later inspection reports the permission granted. `--permissionless` skips the request, skips Settings, and does not drive the Bloom UI. Programmatic comparisons still run. When a compiled Bloom process is already running, the command and `molly_verify` read that process and require `MollySurfaces` to be loaded in it. They do not launch Bloom, and they do not accept the first Bloom.app on the process list when `BLOOM_APP` names another app. `--candidate` has to match the installed commit. A flag that only has the right shape is `CANDIDATE_MISMATCH` or `CANDIDATE_UNVERIFIED`, and the checks do not run. M04.2, M04.3, and M04.12 still need the Bloom plugin to have recorded the screen it showed. `molly:host-observe` writes `acceptance-native/<check>.json` from that screen, and only after it re-reads the listed project or task. `--permissionless` does not read those files, so `release_complete` stays false while the observation is missing. `--retry-native-ui` reruns the permission-blocked checks after you change the permission, and it refuses the saved evidence when the candidate SHA or the verifier environment differs. A failed retry inspection leaves the previous check files unchanged.

On a machine that is not a Mac, both permissions are `unsupported`. That is a property of the verifier environment. It is not a Molly product failure, and it is not a grant. On a Mac, Molly reports the state it observed, so a Screen Recording or Accessibility grant stays `granted`. Checks that do not need the permission still run.

## Limitations

- A record with `counts: null` skips the test-count checks unless the manifest marks the subcase `test_bearing: true`, in which case counts are required.
- A record may leave out both protected test digests unless the manifest marks the subcase `protected_digests: true`. Only M11.10 sets it, so a record of an M06 subcase without digests is not rejected.
- `lock_sha256` and `intervention` are recorded and reported but not compared against anything.
- The gate checks that each claim in the M01.5 `claims.json` names a test or a manifest subcase. It holds no source tree, so it cannot check that a named test exists. `tests/Unit/Acceptance/LaunchClaimsTest.php` checks the test names in `docs/acceptance/claims.json` against the test files.
- The gate takes each junit file's `os_family` and `php` from `test_runs`. The junit format does not record them, so the gate cannot compare them with the run itself.

## Tests

`tests/Acceptance/AcceptanceGateTest.php` builds a complete, passing evidence set for every subcase in the frozen manifest, then breaks one thing per test and checks that the gate rejects it with the expected code. Each negative control restores the evidence and checks that the gate accepts it again. The M11.8 control on a built candidate is described above. The M01.5 controls add an unmapped claim, a claim mapped to a subcase the manifest does not have, and malformed claims evidence. `tests/Acceptance/CandidateBuildTest.php` builds a throwaway repository twice, once under a different umask, and compares the sha256 values. `tests/Acceptance/HelpMatrixTest.php` runs `bin/molly-help-matrix` against a stub artisan file for each exit code, and against this package's own commands. `tests/Acceptance/WrongExpectedOutputControlTest.php` is the M11.3 control described above. `tests/Feature/DocExamplesRunnerTest.php` checks the plan against the pages and runs `bin/molly-doc-examples` on a small page with a passing, a failing and three not-run steps.

```bash
vendor/bin/pest tests/Acceptance
```
