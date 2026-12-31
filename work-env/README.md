# Molly for Merry in the work environment

Refs MME-10217. This branch contains the configuration and instructions for running Molly with Merry, using Claude through a work subscription. Molly is built and run as a separate program. Merry does not depend on Molly as a Composer package.

## Configuration files

| File | Loaded by |
| --- | --- |
| [loop-config.yaml](loop-config.yaml) | Nobody yet. It is a draft of the **MME-10216 export format**, which has not been implemented. Neither \`molly-core\`, \`molly-gate\` nor Merry imports it. Use it as the specification for the manual twelve-step procedure below. |
| [workflow.yaml](workflow.yaml) | \`molly-core run --workflow\`, through Merry's \`MERRY_MOLLY_WORKFLOW\`. It covers the build and independent verification part of step 5. Copied from Merry's \`resources/loop/molly/workflow.yaml\`. |
| [routing.json](routing.json) | \`molly-core run --routing\`, through Merry's \`MERRY_MOLLY_ROUTING\`. Copied from Merry's \`resources/loop/molly/routing.json\`; no fallback to another provider. |

The twelve steps themselves are built into \`crates/molly-loop\`. Test locking is built into \`molly-gate\` and uses the account's \`~/.molly/gate\` records.

Models in the draft file are read from environment variables. The configured model defaults to \`MOLLY_LOCAL_MODEL\`; \`MERRY_LOOP_PLANNER_MODEL\`, \`MERRY_LOOP_EXECUTOR_MODEL\` and \`MERRY_LOOP_REVIEWER_MODEL\` override it for individual tiers. Molly pull request #392, which reads the default model through Prism with \`MOLLY_LOCAL_MODEL\` and \`MOLLY_PROVIDER\`, was not merged when this branch was created. The current \`molly-core\` takes its models from \`workflow.yaml\` and \`routing.json\`. Merry requires full \`claude-\` model IDs in those two files.

## Build and install

Prerequisites: Git, GitHub CLI (\`gh\`), Rust through rustup (this repository pins the toolchain in \`rust-toolchain.toml\`), PHP 8.4 or later for Merry (Molly itself needs 8.3 or later), Composer 2, Python 3, uv and Claude Code.

\`\`\`sh
gh auth login
gh repo clone sifrious/molly -- --branch work-env/merry-12-step
cd molly
cargo build --locked --release -p molly-core --bin molly-core -p molly-gate --bin molly-gate
mkdir -p "$HOME/.local/bin"
install -m 755 target/release/molly-core target/release/molly-gate "$HOME/.local/bin/"
export PATH="$HOME/.local/bin:$PATH"
molly-core capabilities --json
molly-gate --help
\`\`\`

Build both binaries from the same commit. The capabilities output should report \`loop_records\`, \`loop_run\` and \`provider_allow_list\`. After installing, you can delete Molly's \`target/\` directory to free disk space.

Log in to Claude Code with the approved work subscription: \`claude auth login\`. Do not use a metered API key.

## Point Merry at Molly

From the parent directory containing \`molly\`:

\`\`\`sh
gh repo clone sifrious/merry
gh repo clone sifrious/committed-ui
gh repo clone sifrious/page-atlas
git -C committed-ui switch --detach 028f15586cf744860220f48253c8f6c83ca25c00
git -C page-atlas switch --detach cee73d72eb409ddce9c80306cce0331978aed9d3
cd merry
bin/setup
python3 - <<'PY'
from pathlib import Path
merry = Path.cwd()
molly = merry.parent / "molly"
home = Path.home()
values = {
    "MERRY_MOLLY_BINARY": str(home / ".local/bin/molly-core"),
    "MERRY_HANDOFF_GATE_BINARY": str(home / ".local/bin/molly-gate"),
    "MERRY_HANDOFF_GATE_HOME": str(home / ".molly/gate"),
    "MERRY_MOLLY_WORKFLOW": str(molly / "work-env/workflow.yaml"),
    "MERRY_MOLLY_ROUTING": str(molly / "work-env/routing.json"),
    "MERRY_HANDOFF_PEOPLE": "Mary Perry",
    "MERRY_CLAUDE_ONLY": "true",
}
p = merry / ".env"
lines = [l for l in p.read_text().splitlines() if l.split("=", 1)[0] not in values]
p.write_text("\n".join(lines + [f'{k}="{v}"' for k, v in values.items()]) + "\n")
PY
php artisan config:clear
php artisan merry:loop:status
\`\`\`

If you change the people allowed to lock tests, use the name you pass to \`molly-gate\`. Keep \`MERRY_CLAUDE_ONLY\` on. Merry starts \`molly-core\` with a cleared environment and restricts Molly to Claude.

The two repositories share \`contracts/wave0\`. When this branch was prepared, Molly differed from Merry's \`main\` in \`contracts/wave0/schemas/run-result.schema.json\` and \`contracts/wave0/validate.php\`; see the open gaps below.

## Run the twelve steps with Claude

| Group | Steps |
| --- | --- |
| Identify | 1 \`hypothesis\`, 2 \`evidence\`, 3 \`statement\` |
| Act | 4 \`inventory\`, 5 \`fix\`, 6 \`system_check\`, 7 \`plan_comparison\`, 8 \`drafts\`, 9 \`publish\` |
| Maintain | 10 \`monitor\`, 11 \`compare\`, 12 \`follow_up\` |

### Merry's built-in loop

1. A person approves automatic test locking once, in their own terminal: \`molly-gate approve-auto-lock --by "Mary Perry" --reason "Automatic locking of step 4 RED tests"\`. Without this approval, a person locks each test manually.
2. In Merry, start the server and worker with \`php artisan merry:serve start --port=8000\`.
3. Open a change run with the complete ticket:

   \`\`\`sh
   php artisan merry:loop:steps --open="MME-xxxx: the complete ticket text" --title="Short title" --repository=merry
   \`\`\`

4. Continue an existing run with \`php artisan merry:loop:steps <run>\`. Answer any questions Merry raises. Merry sends its twelve-step records to \`molly-core loop\` and starts \`molly-core run --loop\` for the fix after the tests are locked.
5. Check the independent verdict, then run Merry's tests and gate before publishing.

### Manual procedure with the draft configuration

Set the configured model in your shell. Use a strong Claude model for planning and review, and a lighter one for execution.

\`\`\`sh
export MERRY_LOOP_PLANNER_MODEL=claude-opus-5-5
export MERRY_LOOP_EXECUTOR_MODEL=claude-sonnet-5-5
export MERRY_LOOP_REVIEWER_MODEL=claude-opus-5-5
\`\`\`

1. Read the existing Linear ticket. Create an isolated worktree of the project being changed and record its base commit.
2. Start \`claude --model "$MERRY_LOOP_PLANNER_MODEL"\` and give it the complete ticket and Molly's \`work-env/loop-config.yaml\`. Ask it to complete steps 1 to 3 and write a frozen handoff listing every seam, allowed file and acceptance check.
3. Use \`claude --model "$MERRY_LOOP_EXECUTOR_MODEL"\` for step 4. Confirm the new tests fail for the stated reason, then lint and format them. Lock each test before building:

   \`\`\`sh
   molly-gate lock-test --task /path/to/task.json --test tests/Feature/ExampleTest.php --auto -- php vendor/bin/pest tests/Feature/ExampleTest.php --log-junit '{junit}'
   \`\`\`

   Omit \`--auto\` for a manual lock. If you are not using a Molly task file, record the test's SHA-256 outside the executor's workspace and make the test read-only.
4. Build one ticket at a time with the executor. Make one call per file and include a complete sibling example. Give it a small starting graph slice and let it look up the rest. Do not truncate the ticket or source.
5. Check that every referenced class, method, command and test helper exists. Run \`php -l\` and Pint on changed files, never on locked tests.
6. In a separate checkout, confirm the locked tests are unchanged and rerun them. Run \`composer test\` and, in Merry, \`php -d memory_limit=1G artisan merry:gate merry --staged --run-tests\`. Start a new \`claude --model "$MERRY_LOOP_REVIEWER_MODEL"\` session for steps 6 and 7.
7. If review rejects the change, return to step 5 with all findings. Stop and ask a person when the attempt limit is reached.
8. Complete steps 8 to 12: draft, publish with approval, monitor, compare and record follow-ups.

Merry's baseline commit gate recorded no passing result when this handoff was prepared: \`merry:gate\` ran out of memory at both 256 MB and 1 GB, in \`app/Support/FactCache.php\`. The Merry test suite had shown failures and warnings but was stopped when the work moved to this Molly branch, so there is no final test result.

## Repository rules

- Author and commit as \`Mary Perry <83845130+sifrious@users.noreply.github.com>\`:

  \`\`\`sh
  git config user.name "Mary Perry"
  git config user.email "83845130+sifrious@users.noreply.github.com"
  \`\`\`

- Reference tickets with \`Refs MME-xxxx\`. Never use \`Closes\`, \`Fixes\` or \`Resolves\`.
- Add no AI attribution or \`Co-authored-by\` trailers.
- Never edit a locked test. Only a person can decide to replace one.
- Never use \`--no-verify\`. Do not force-push, or amend or rebase pushed commits, without confirmation.
- Work in isolated worktrees and leave existing dirty checkouts alone.
- Keep private codenames out of commits and files.
- Do not commit secrets or machine-specific paths.
- Do not run the full test suite in the pre-push hook; Molly runs the full suite in hosted CI.
- Do not add Molly to Merry's Composer dependencies, and do not add another model provider to Merry.

To install Molly's commit and push hooks on a new machine, run \`composer install\` in the Molly checkout, or \`git config core.hooksPath .githooks\`. Install Lefthook and Semgrep as well. The pre-push check for private codenames needs the scrub map described in [contributing](../docs/contributing.md).

## Open gaps

1. Merry has no independent verifier of its own for Claude loop runs, separate from the planner and executor ([MME-9593](https://linear.app/sifirous/issue/MME-9593)). It currently relies on Molly's binaries.
2. Merry ships no pre-push hook, so a push is not blocked automatically when the independent verification is missing or failed.
3. Molly has no importer for the twelve-step export file ([MME-10216](https://linear.app/sifirous/issue/MME-10216)). The planner-to-executor handoff and model tier policy inside Merry are also open (MME-9590, MME-9591).
4. The shared \`contracts/wave0\` files listed above differ between the two repositories and should be reconciled.
5. Merry's baseline commit gate exhausted memory.
6. No complete twelve-step run with the real work Claude subscription was done for this handoff.

