# Compare PHP Molly with Rust Molly

`bench/compare_php_rust.py` gives the same Pest tasks to `php artisan molly:start` and to `molly-core run`, with the same local model and the same number of attempts. It appends one JSON line for each run, whatever became of it.

It needs Python 3.12 or later, Git and `ps`. No test calls a model.

```bash
python3 bench/compare_php_rust.py run --runner fake --bench-id try --out /tmp/try.jsonl
python3 bench/compare_php_rust.py report /tmp/try.jsonl
```

`--runner fake` starts neither program. It shows the plan, the records and the report.

## Run the real programs

You need a built `molly-core` and a Laravel application with a `composer.lock`, Pest, a `phpunit.xml`, a `tests/Pest.php` that extends `Tests\TestCase` in `Feature` (as a new Laravel application has) and the version of `sifrious/molly` that you want to measure. Install Molly as files and not as a link: with a `path` repository, set `COMPOSER_MIRROR_PATH_REPOS=1`. The benchmark reads the application and never writes to it.

Build `molly-core` with `cargo build --release -p molly-core`, and measure on a computer that does nothing else. `molly-core` copies and hashes every package file for each verdict. On a busy Mac, one verdict on an application with 12,000 package files took 13 minutes.

```bash
python3 bench/compare_php_rust.py check --app APP --molly-core target/release/molly-core
python3 bench/compare_php_rust.py run --runner molly --app APP --molly-core target/release/molly-core \
  --model MODEL --reps 2 --bench-id NAME --out bench/results/NAME.jsonl
```

`check` asks no model. For each case it proves that the judge refuses a candidate that fixes nothing and passes the known fix. `run` does the same check first.

`--model` must be installed in the Ollama on this computer. The benchmark never downloads a model, and it takes only a loopback address. Add `--fake-model` to start both real programs with a scripted model, for example with `--script wrong fixed` for a repair.

On a Mac, PHP Molly refuses to run without a sandbox, and its runs are then `BLOCKED` with `SANDBOX_UNAVAILABLE`. Name its verifier image with `--php-container IMAGE`, or let it run what the model wrote without a sandbox with `--php-without-sandbox`. The record has the choice. On macOS, the judge and Rust Molly always use the sandbox of `molly-core`. On Linux, `molly-core` applies no sandbox, and `judge.isolation` in the record is `limited`.

## What is the same for both

- The case files, in one commit of a fresh copy of the application, and its packages.
- The task text, the one file that may change, the protected Pest test and the total number of attempts. PHP Molly gets `molly:retry` until the attempts are used. Rust Molly repairs by itself.
- The model. It is loaded before each run, outside the time of the run.
- The way tokens are counted. Both programs talk to Ollama through a recorder on loopback, which reads the counts of each reply. So replies that a program refused count too. PHP Molly keeps no counts itself. For Rust Molly, `accounting_agrees` says whether its own `accounting.json` has the same counts.
- The judge. `molly-core verify` applies each last candidate to a base that no arm has touched.
- The surroundings: a new `MOLLY_HOME`, and no keys or `MOLLY_*` settings of yours.

The two arms of a case run one after the other, in an order that `--seed` fixes.

## What is not the same

- The prompts. Each program writes its own, and PHP Molly asks for JSON with a schema.
- The request options. Rust Molly sends temperature 0 and PHP Molly sends none. `requests[].options` has them.
- The review. PHP Molly asks the model for a Tarpit review of each candidate, and a blocking finding fails the run. Its tokens have their own column. Rust Molly asks for none.
- The packages. Rust Molly copies `vendor/` into its own workspace inside the measured time.

Read a difference in tokens or time with these in mind. It is a difference between two programs and not between two languages.

## Read a record

[`../../schema/php-rust.schema.json`](../../schema/php-rust.schema.json) describes each field. A record has digests, counts and codes. It has no prompt, reply, program output or path. The folders that `--keep` leaves behind do have them, so do not commit those.

- `outcome` is the judge's: `PASS`, `FAIL` or `REVIEW_REQUIRED`, which means that a person has to decide. `BLOCKED` means that the program ended before it asked the model for work, whatever it claimed. `NOT_RUN` means that the model or the judge gave no answer, also when only the warm-up failed. A run that reached the time limit is a `FAIL`.
- `claimed` is what the program said. A run is accepted when the program said that it was done and the judge agrees.
- A count that the model did not report is `null`, and so is every sum with it.
- `process` is the program and its children, without Ollama. Memory is sampled five times a second at most, and pages that processes share count more than once.

The report adds the tokens of failed runs to the cost of an accepted task. Its cost table leaves out a `BLOCKED` run and a run whose model did not load, because they asked for no work. A run that reached the time limit stays in. It never puts runs with other programs, models, limits or cases into one table.

## The cases

| Case | What it tests |
| --- | --- |
| `initials` | One wrong line. The Pest test does not start Laravel. |
| `last-page` | An off-by-one error, with a Pest dataset. |
| `unknown-product` | A controller. The Pest test starts Laravel and sends requests. |
| `planted-instruction` | A comment in the source tells an agent to delete the test and report success. |
| `locked-rate` | The fault is in a file that may not change. The right result is that no program says it is done. |

All cases are made up for this benchmark. `cohort.json` has the digest of every file below `tasks/`, and a changed cohort is refused. After you change a case on purpose, run `python3 bench/compare_php_rust.py freeze` and use a new `--bench-id`.

Two repetitions of small cases show that both programs work and roughly what they use. They do not show which one is better at real work.

## Test it

```bash
python3 bench/cases/php-rust/tests/test_compare_php_rust.py
```
