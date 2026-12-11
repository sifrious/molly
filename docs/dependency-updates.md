# Dependency updates

Molly checks for dependency updates on the machine that builds it. No hosted bot opens the pull requests and no GitHub Action runs them. This page covers the first slice of [MME-9632](https://linear.app/sifirous/issue/MME-9632): a scheduled report. It does not create branches or pull requests yet.

## The report

`bin/molly-dependency-report` runs two commands from the repository root:

- `composer outdated --locked --direct --format=json`
- `cargo update --dry-run --verbose`

It groups the results and writes a Markdown file and a JSON file to `~/.local/share/molly/dependency-reports` (set `MOLLY_DEPS_REPORT_DIR` to change it). It also prints the Markdown. It changes no branch, no lockfile and no file in the repository, and it pushes nothing.

Groups are:

- `Laravel framework`: `laravel/framework`, `laravel/ai`, `laravel/prompts`, `illuminate/*`
- `dev tools`: Pest, PHPUnit, Pint, Mockery, Orchestra and similar
- `sifrious packages`: every `sifrious/*` package. One pinned to a `dev-*` branch or a commit reference is marked "not moved without an explicit group rule", because a later update job must not move it silently.
- `other Composer packages`
- `Rust crates`, with two kinds of row. `lockfile update` is what `cargo update` would change. `needs Cargo.toml change` is a newer release outside the current version requirement, with the Rust version it needs when Cargo says so.

A missing `composer` or `cargo` fails the run with exit 1 and writes no report. The script never reports "no updates" for a tool that did not run.

## Schedule it with launchd

The job skips, and records that it skipped, when less than 20 GB of disk is free (`MOLLY_DEPS_MIN_FREE_GB`) or the one-minute load average is above 8 (`MOLLY_DEPS_MAX_LOAD`). A skip exits 75.

Print an agent for this checkout, and load it yourself. Nothing installs it for you:

```bash
bin/molly-dependency-report --print-plist > ~/Library/LaunchAgents/local.molly.dependency-report.plist
launchctl bootstrap "gui/$(id -u)" ~/Library/LaunchAgents/local.molly.dependency-report.plist
```

The agent runs on Mondays at 03:30 with a low priority. Remove it with `launchctl bootout "gui/$(id -u)/local.molly.dependency-report"`.

Run the tests with `python3 -m unittest discover -s tests/Deps -p 'test_*.py'`.

## What is not done yet

- One branch per update group, the local gates on each branch, and a pull request for the ones that pass. The report is the input for that.
- Burdgen needs the same job, with npm added and an explicit group rule for its pinned `sifrious/*` packages.
- `.github/dependabot.yml` is still in the repository, so Dependabot still opens Composer pull requests that nothing tests. Removing it needs the owner's approval. When it goes, replace the Dependabot sentence in [Contributing](contributing.md) with a pointer to this page.
