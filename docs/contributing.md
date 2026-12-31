# Contributing

This page is for changing Molly itself. To use Molly in an application, start with [Getting started](getting-started.md).

## Run the checks

```bash
composer install
```

`composer install` and `composer update` set `git config core.hooksPath .githooks`. Run that command yourself if you installed with `--no-scripts`. The hook in `.githooks/pre-commit` then runs on every commit:

- `composer validate --strict`
- `vendor/bin/pint --test --dirty --format agent`
- `python3 bin/molly-docs-check`
- Pest on staged files under `tests/`. The flags match the old package-test job: `--fail-on-warning`, `--fail-on-risky`, and `--fail-on-phpunit-warning`. A commit that stages PHP under `src/` and no test file still finishes the hook, and it tells you to run `composer test` before you push. The full suite is too slow to run on every commit.

The `.githooks/commit-msg` hook checks every commit message. It fails on `Closes`, `Fixes` or `Resolves` before a `MME-` ticket id, and on a private codename. See [Review-comment checks](#review-comment-checks).

## Push gates

`.githooks/pre-push` runs the `pre-push` jobs in `lefthook.yml` before a push leaves your machine. Install [Lefthook](https://github.com/evilmartians/lefthook) once (`brew install lefthook`). The jobs run in this order and the first failure stops the push, with the job name and its output on screen:

- `required tools`: `composer`, `python3`, `semgrep`, `cargo` with `rustfmt` and `clippy`, `vendor/bin/pint` and `vendor/bin/pest` must exist. A missing one fails the push and names the fix. Nothing passes because a tool is absent.
- `pushed commits are tested`: the jobs below read the files in the folder that you push from. This job stops a push that brings something else. See [what the push jobs test](#what-the-push-jobs-test).
- `semgrep rules`, `commit messages`, `private codenames`, `tests accompany production code` and `gate check tests`: the [review-comment checks](#review-comment-checks). They take about a minute, most of it in the tests of the checks, and run before cargo, so a bad commit message stops the push early. They compare `origin/main..HEAD`, so fetch first. `private codenames` also reads the refs that you push.
- `built page files`: builds the pages and compares them with `resources/dist` when the push changes a [page file](#built-page-files). It runs after `tests accompany production code`.
- `cargo fmt`: `cargo fmt --all --check`
- `cargo clippy`: `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test`: `cargo test --workspace`, run once at the default thread count. The end-to-end tests start `molly-core` with a 30 s lease and make a killed or paused holder's lease expire by backdating `lease.json` (`Run::expire_lease` in the test support), so they do not wait on a wall clock or depend on machine load. One test, `a_killed_holders_lease_expires_by_wall_clock_alone`, still waits out a short real lease. The job unsets `GIT_DIR` and the other variables git exports to a hook, because some tests make a throwaway repository and commit in it. It also unsets `MOLLY_PROVIDERS` and sets `MOLLY_ENV_FILE=/dev/null`, so a provider list in your shell or in [your Molly env file](providers.md#the-molly-env-file) cannot change the result. Many tests start `molly-core` with a fake Ollama, and a list that leaves out `ollama` refuses them. Run `cargo test` by hand the same way when you have such a list: `env -u MOLLY_PROVIDERS MOLLY_ENV_FILE=/dev/null cargo test --workspace`.
- `composer validate`: `composer validate --strict --no-interaction`
- `pint`: `vendor/bin/pint --test --format agent`, the whole tree. `pint.json` leaves out `tests/Fixtures/test-authoring/bad-inlined-home-counter.php` and `tests/Fixtures/test-authoring/rc9-hello-counter/HelloCounterTest.rc9.php`, because tests read them byte for byte as deliberately badly formatted input.
- `documentation links`: `python3 bin/molly-docs-check`
- `pest (tests/Unit)`: `vendor/bin/pest tests/Unit` with the same flags as the pre-commit hook, and with the `DB_*` environment variables unset so a shell that points at a database cannot change the result. It takes about 12 seconds.

**The full Pest suite is not a push gate.** It takes about 11 minutes here, and on unmodified `main` 19 feature tests fail on the Mac Studio: the Orb, queue, orphan-process, signal, readiness-page and Amp-connection tests. Causes include a child process that runs out of its 128 MB memory limit in `ConversationStore`, child processes that stay `running`, and readiness and Amp assertions. [MME-9641](https://linear.app/sifirous/issue/MME-9641/molly-test-19-feature-tests-fail-on-unmodified-main-on-the-mac-studio) lists them. Full Pest comes back into pre-push once that ticket is fixed. Until then, run `composer test` yourself before a change is tipped.

The `cargo test` and Pest jobs unset `GIT_DIR` and the other variables git exports to a hook. Some tests build a throwaway repository and commit in it, and with `GIT_DIR` set those commands land in the repository you are pushing from.

Every job runs on every push. There are no file globs, because the PHP parity tests read the Rust crates, and Lefthook passes a job it skips for "no matching push files". The hook therefore calls `lefthook run pre-push --force`. Run `lefthook run pre-push --force </dev/null` to try the gates without pushing. `pushed commits are tested` and `private codenames` read the pushed refs from standard input, and without `</dev/null` they wait for your keyboard. Add `--job "cargo fmt"` to run one job. A full run takes several minutes, almost all of it in `cargo test` and Pest. `PATH` must include `cargo`; on a Mac with Homebrew's `rustup`, that is `/opt/homebrew/opt/rustup/bin`.

Git connects to the remote before it runs the jobs, so the connection is idle for minutes, and GitHub can close it. Then every job passes and the push still does not arrive: the output has `Connection to github.com closed by remote host.` and no line with `->` at its end, and the branch on GitHub is the old one. Push again with a connection that stays awake:

```bash
GIT_SSH_COMMAND="ssh -o ServerAliveInterval=20 -o ServerAliveCountMax=15" git push origin HEAD
```

To keep the connection awake for every push through the `github.com-sifrious` SSH alias, add or merge this into `~/.ssh/config`:

```sshconfig
Host github.com-sifrious
    HostName github.com
    User git
    ServerAliveInterval 30
    ServerAliveCountMax 3
```

SSH sends a keepalive after every 30 seconds without a response. Add these settings to the existing `github.com-sifrious` section and keep that section before any `Host *` section, because SSH uses the first value it finds.

The `cargo test` job tests only the crates changed since `origin/main`. For `molly-core`, it runs `cargo test -p molly-core --bins`, plus integration tests that the change edits and integration tests named after the changed modules. A few integration tests that take more than a minute are left to hosted CI unless the change edits them. Hosted CI ([`.github/workflows/molly-pipeline.yml`](../.github/workflows/molly-pipeline.yml)) runs the full `cargo test --locked --workspace`.

`lefthook install` refuses while `core.hooksPath` is set, and `composer install` sets it. Leave `core.hooksPath` as it is: git then runs `.githooks/pre-commit` and `.githooks/pre-push`, and the second calls Lefthook. If you would rather let Lefthook own the hooks, run `lefthook install --reset-hooks-path`. The `pre-commit` job in `lefthook.yml` runs the same `.githooks/pre-commit`, so the commit checks stay. Do not do this in a clone that shares its Git directory with other worktrees, because `core.hooksPath` is shared.

`git push --no-verify` skips the hook. That is a choice for a person, not for an agent. A push that skipped the gates is still not landed until the tip, the human check, and the push to `main` have happened.

### What the push jobs test

The jobs read the files in the folder that you push from. `git push origin feature` sends `feature` whatever branch is checked out, so the job `pushed commits are tested` compares the two before the other checks run. It stops the push when one of these is true:

- A pushed branch or tag leads to a commit that is not checked out and not in `origin/main`. Check that commit out and push from there. A worktree is enough, and a new one needs `composer install` first.
- You changed a file and did not commit it. Commit it, or push from a clean worktree.
- Git does not know a file, and the file is in a folder that has files of the commit, such as `crates/` or `docs/`. A source file that you forgot to add makes every test pass here, and the pushed commit does not have it. Commit it. If it is not meant for the repository, name it in `.gitignore` or in `.git/info/exclude`.

```text
refs/heads/feature leads to 1a2b3c4d5e6f, and 9f8e7d6c5b4a is checked out.
Changed and not committed: src/Molly.php
Git does not know: crates/molly-core/src/new.rs
```

The job names at most ten of each and counts the others. A file at the top of the repository or in a folder of its own, such as `notes.txt`, is named and stops nothing.

The two points about files count when the push brings a commit that `origin/main` does not have, and when you run the jobs by hand. So you can delete a branch, or push a tag on an old commit, from any folder.

Because of the first point, `origin/main..HEAD` has every commit that a push brings. The checks that take a range, such as `commit messages`, read exactly that. The job looks once, at the start: it does not see a file that you change while the tests run.

### Review-comment checks

These come from review comments that repeated across pull requests ([MME-9630](https://linear.app/sifirous/issue/MME-9630)). Every finding prints the file, the line, the rule id and the review comment it came from. All of them run on your machine. Semgrep runs the open source CLI against the rules in this repository, with metrics and the version check off. There is no login, no registry rule set and no `semgrep ci`.

| Rule | Where | What it does |
| --- | --- | --- |
| 1. Private codename | `commit-msg` hook and the `private codenames` push job | The hook reads the commit message. The push job reads what the push publishes: every line of a commit, such as its author and its message, the name and the contents of each file that a commit adds or changes, every line of a tag, and the name of each pushed branch or tag. Both fail when a codename appears there, ignoring ASCII case. |
| 2. `Closes` instead of `Refs` | `commit-msg` hook and the `commit messages` push job | Fails on `Closes`, `Fixes` or `Resolves` in any tense followed by `MME-1234`, `#1234`, `owner/repo#1234` or a Linear issue URL, and on one of those words alone on a line (`Closed`, `Fixes:`). Write `Refs MME-1234`. |
| 4. Production code without a test | `tests accompany production code` push job | Prints `REVIEW REQUIRED` when `crates/*/src` or `src/` changed and no test did. It never fails the push and it never stays silent. |
| 5. Linear search inside a loop over the same collection | `semgrep rules` push job | Advisory Semgrep rule for Rust and PHP, in `.semgrep/`. |

Rules 3 and 6 are not implemented: no review comment was found to base them on.

**The codename list is not in this repository.** Rule 1 reads the Linear scrub map: `$MOLLY_SCRUB_MAP`, else `~/.config/molly/linear-scrub.json`, the same file the tracker reads. The check prints which entry matched by number and never prints the word. A file path or the name of a ref that holds a codename is withheld too: the finding names the entry number in its place. The same goes for a line of an error message. Tests in `tests/Gates` check this for a file name, a nested path, file content and a commit message, run directly and through the Lefthook job. Other tools in the push (Pint, Semgrep, cargo) print the paths they report, so a file whose name holds a codename can still show up in their output. A missing list fails the check, because passing without one would hide a leak. If you have no list, point `MOLLY_SCRUB_MAP` at a file that contains `{}`: that is a choice to skip the check, and the output says it checked zero names.

A push publishes every version of a file that its commits hold. So the push job reads each version of each file that a commit adds or changes, the whole file and not only the changed lines. A finding names the commit. Rewrite that commit, because a later one that removes the name does not take it out of the push. The check reads bytes as text, so it does not see a name inside of a compressed file or of a file in UTF-16.

The push job reads what you push, whatever branch is checked out, because Git gives the refs of the push to the hook. It reads a tag also when the commit behind it is public already. Deleting a branch publishes nothing, so you can delete one whose name holds a codename. A ref that leads to a file or a folder, and not to a commit, stops the push. A push with `--no-verify` is not read.

To check a tag or another branch before you push it, give the check the line that Git would give:

```bash
id=$(git rev-parse v1.0)
echo "v1.0 $id refs/tags/v1.0 $id" | python3 bin/molly-gate-checks codename --range origin/main..HEAD --pushed
```

**Rule 2 is a message check, not a Semgrep rule.** It cannot tell whether a slice is partial, so it refuses every closing keyword. For the final slice of a ticket, a person sets `MOLLY_FINAL_SLICE=MME-1234` for that commit or push, which allows that ticket only. Check a pull request body before you submit it:

```bash
python3 bin/molly-gate-checks refs --text-file pr-body.md
```

Run the checks by hand:

```bash
bin/molly-semgrep                                   # semgrep test .semgrep/, then scan the repository
python3 bin/molly-gate-checks refs --range origin/main..HEAD
python3 bin/molly-gate-checks codename --range origin/main..HEAD
python3 bin/molly-gate-checks tests --range origin/main..HEAD
python3 bin/molly-gate-checks ui --range origin/main..HEAD
python3 bin/molly-gate-checks tested </dev/null
python3 -m unittest discover -s tests/Gates -p 'test_*.py'
python3 -m unittest discover -s tests/Bench -p 'test_*.py'
```

`semgrep test .semgrep/` runs the positive and negative fixtures next to each rule (`# ruleid:` lines must match, `# ok:` lines must not). The scan excludes `.semgrep`, `target` and `vendor`. The Python tests use a made-up codename and a temporary Git repository, and they unset the `GIT_*` variables so a hook cannot leak into them.

The Semgrep rule is a heuristic. It sees a search of the same name that the loop iterates, and it misses a search hidden behind a helper or a closure. A finding means "look at this"; if the collection is small and capped, say so in a comment.

### Built page files

`resources/dist` holds the built pages, because an application that uses Molly has no Node. When a push changes a file in `resources/js`, `resources/css`, `resources/fonts` or `resources/dist`, or changes `vite.config.js`, `package.json` or `package-lock.json`, the job `built page files` runs `npm run build` and compares the result with the committed files, byte for byte. This takes about four seconds. A push that changes none of these files builds nothing and needs no Node.

The job builds the last commit, not your working tree, and it builds in a temporary folder. It removes that folder when it ends, also after a failed build or an interrupted push. The push stops when:

| Message | What to do |
| --- | --- |
| `node_modules is missing` | Run `npm ci`. |
| `node_modules is not what package-lock.json asks for` | Run `npm ci`. The message lists each package with the installed and the locked version. |
| `npm run build failed` | Correct the error that Vite prints below the message. |
| `file(s) of resources/dist are not what npm run build makes` | Run `npm run build` and commit `resources/dist`. |

The last message also names your Node and npm versions. The same sources gave the same bytes in every build on one Mac with Node 22. If a fresh build still differs from the committed files, compare the versions before you commit it: another version can build other bytes from the same sources.

```bash
npm ci
npm run build
git add resources/dist
python3 bin/molly-gate-checks ui --range origin/main..HEAD   # after the commit
```

### Why there was no pre-push hook

[MME-7380](https://linear.app/sifirous/issue/MME-7380/molly-run-the-full-suite-before-every-merge) asked for a pre-push gate and is marked Done, but `main` had no `.githooks/pre-push`. Pull request #148 added one (`.githooks/pre-push` and `bin/molly-suite`, which records a passing full-suite result per commit under `.git/molly/suite`). It was opened on top of the MME-7383 branch, not on `main`, and it merged into that branch after pull request #146 had already merged that branch's work into `main`. The hook never reached `main`. Pull request #152 carries the same commit against `main` and is still open. This page does not describe the record-based gate as current, because it is not on `main`. If #152 lands, it will conflict with `.githooks/pre-push` here, and that change should decide whether the record check or the Lefthook jobs stay.

The same suite, without waiting for a commit:

```bash
composer test
vendor/bin/pint --format agent
```

`bin/molly-release-gates` is the check to run before a release. It adds `bin/molly-docs-check --release`, `composer audit --locked`, and a `composer archive` check that `composer.lock` is not in the zip.

These used to run on GitHub Actions. A push does not run them. Run them on the machine you release from:

- Lowest and highest dependency sets. With Composer's default advisory policy, the lowest lane resolves `laravel/ai` 1.3.0 with `laravel/framework` 12.77.0, because Composer does not load `laravel/ai` 1.0.0 (security advisories PKSA-vfs7-5xz6-7srf and PKSA-q4kk-fdbg-szk2). `composer update --prefer-lowest --prefer-stable` on PHP 8.3, then the package suite. `composer update --prefer-stable` on PHP 8.5, then the package suite. `scripts/acceptance/package-matrix.sh` runs all twelve lanes of acceptance check M10.1 (PHP 8.3, 8.4 and 8.5, each with Laravel 12 and 13 and with the lowest and the highest dependencies) in clones of `HEAD` and writes `ci-matrix.json` with one result per lane. A lane whose PHP version is not installed is recorded as `BLOCKED`, and the script exits 1 unless every lane is `PASS`. Name a PHP binary with `MOLLY_MATRIX_PHP_8_3`, `MOLLY_MATRIX_PHP_8_4` or `MOLLY_MATRIX_PHP_8_5`.
- Fresh Laravel 12 and 13 installs, and the archive size check in [Publishing](publishing.md#download-size).
- Coverage: `vendor/bin/pest --colors=never --coverage-text`
- Local UI mutation, which needs Xdebug: `vendor/bin/pest tests/Feature/LocalUiBoundaryTest.php --mutate --class='Sifrious\Molly\Http\LocalUi' --min=100 --no-cache --colors=never`
- HOL Guard plugin scan (minimum score 80, fail on high). This repository has no local scanner for that check.

Dependabot opens Composer update pull requests. It is not configured to open GitHub Actions bumps. GitHub Actions checks pull requests to main in [.github/workflows/molly-pipeline.yml](../.github/workflows/molly-pipeline.yml).

## What the tests fake

The contract, execution value, journal, lesson map, terminal component, verification evidence and work unit tests do not boot Laravel. They still run under `vendor/bin/pest tests/Unit`. Use `tests/Feature` (or another Testbench-backed unit directory) for database, HTTP, facade and container behavior.

Model responses are faked wherever the model is not the thing under test. Task state, file validation, the Pest subprocess, queue behavior, evidence handling, parallel checks, and the sandbox policy run for real. Jev is tested through Molly's own classifier seam and against Laravel AI's classification fakes in every lane. A live run with a configured model is recorded separately and is not part of the suite.

## Graph snapshots

`tests/Fixtures/graphs` holds a golden snapshot of each graph Molly builds: the project graph for a fixture project, each Laravel guide graph pinned to Laravel 13, the NativePHP desktop and mobile graphs, the Tarpit notes graph, and the glossary terms with their provenance and links. Each file puts every source, node, and edge on its own line, named by type and key, with its endpoints and provenance, so a changed relationship shows up as a one-line diff. The Laravel files leave out a reflected file's digest, line numbers, and package version, because those come from the installed `laravel/framework` release.

The tests never write these files on their own. After an intended graph change, rewrite them and review the diff before you commit:

```bash
MOLLY_UPDATE_GRAPH_GOLDENS=1 vendor/bin/pest --group=graph-golden
git diff tests/Fixtures/graphs
```

The update run marks each rewritten snapshot test incomplete, so it never counts as a passing run.

## Seam conformance records

The PHP record in each bundled pack's `conformance.json` is checked the same way. `tests/Feature/SeamExecutionTest.php` runs the shared controller and command contracts through the full seam plan and fails when the result differs from the checked-in record. After an intended change to a pack, a shared contract or its invariants, the test adapters, or the installed Laravel and Pest versions, rewrite the records on the [recorded lane](seam-conformance.md#lanes), review the diff and run the file again without the flag:

```bash
MOLLY_UPDATE_SEAM_CONFORMANCE=1 vendor/bin/pest tests/Feature/SeamExecutionTest.php
git diff resources/seams/packs
vendor/bin/pest tests/Feature/SeamExecutionTest.php
```

Unlike the graph snapshot update, the conformance update run fails each test it rewrites.

[Seam conformance across languages](seam-conformance.md) describes the records.

## Documentation

When behavior changes, update the guide developers read, the command or configuration reference when a public input changed, and the glossary only for a new term. `AGENTS.md` requires the Unslop rules for prose, UI copy, and commit messages. Do not describe planned behavior as current on the same page without saying so.

The docs are plain Markdown under `docs/`, read on GitHub; there is no site generator. The pre-commit hook checks that every relative link and heading anchor resolves. `bin/molly-docs-walkthrough` regenerates the web interface screenshots from a running application.

## Scope

Recorded live checks cover small tasks through Ollama and Amp, saved tasks, queue-backed web execution, retries, GitHub issue import, Amp connection observation, and Jev advice, plan suggestions, and commit review against TypeSafe. Those checks show that the exercised paths worked in those environments, not that every model or project is supported.

Local Orbs ship; hosted Orbs on another machine are a planned follow-up, described in [Hosted Orbs](execution-targets.md#hosted-orbs). The historical alpha backlog is in [Work packages](work-packages.md).
