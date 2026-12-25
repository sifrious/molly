# approve-and-land: decisions

Branch `wave2/molly-land`, from `wave1/integration` (e9885162). It closes integration item 22 ([integration decisions](../../wave1/decisions/integration.md)) and builds the landing caller R5's decision 9 "Landing" describes ([R5 decisions](../../wave1/decisions/r5.md)). Each decision was made without stopping to ask; where a choice was open it takes the option that fails closed.

## What was built

- `molly_gate::gate::check_approval_record(task, task_file, run_id)` (and the crate-private `check_approval_record_in`) runs the same checks as `check_approval` and returns `Approved { pass, approval, head, head_ref }`: the `Pass`, the approval `Record`, and the `HEAD` commit and branch the approval's snapshot recorded. The work tree still matches them, or the check refuses. `check_approval` now delegates to it and returns only the `Pass`, so callers and tests did not change. It resolves the gate home itself, as R5 decision 19 requires.
- `molly-gate approve-and-land --task <task.json> --run-id <id> --message <text> --author-name <name> --author-email <email> [--by <name>]` (`cli.rs`, `commands.rs` `prepare_landing_in` and `land`, `worktree.rs` `move_branch` and `branch_tip`).
- Tests in `crates/molly-gate/src/adversarial.rs` (they need `Person::for_tests`) and two binary tests in `tests/only_a_person_writes.rs`.

## Flow

1. Usage: every flag is required and non-empty, else exit 2. `--gate-home` is an unknown option (exit 2), as for the other writing commands.
2. An agent environment variable (`person.rs` `AGENT_ENVIRONMENT`) refuses with exit 8 before the task, the gate home or the repository is read.
3. `check_approval_record_in` on the account's own gate home. A refusal prints the `gate_refusal` document and exits 6 with the check's code (`HUMAN_APPROVAL_REQUIRED`, `APPROVAL_DIGEST_MISMATCH`, `DECISION_LOG_INVALID`, `TEST_NOT_LOCKED`, ...).
4. The branch is the one the approval's snapshot `HEAD` named (`head_ref`). A detached `HEAD`, or a ref outside `refs/heads/`, exits 1 with `LANDING_BRANCH_UNKNOWN`: there is no branch the person approved landing on.
5. `worktree::landing_commit(repo, approved_head, approved_files(&approval.body), message, author)`. Any error it gives (HEAD moved, bytes or mode changed, a non-regular file) is exit 6 `APPROVAL_DIGEST_MISMATCH`, whose command is `molly-gate approve ...` for the run.
6. `Person::confirm` asks at the terminal, showing the branch, the parent, the new commit, the files and the author. The `relaxed` setting of R5 decision 23 applies. No person: exit 8.
7. `git update-ref -m <reason> <branch> <commit> <parent>`, three-argument form; for a branch with no commit yet the old value is empty, so git requires that the branch still does not exist. If git refuses and the branch is no longer at the parent, the result is exit 6 `APPROVAL_DIGEST_MISMATCH` ("moved ... the branch was left where it is"). Any other git failure is exit 1 `LANDING_FAILED`.
8. Exit 0 prints `{status: "landed", task_id, run_id, approval_id, branch, commit, parent, files, landed_by, gate}`, where `gate` is the `Pass` JSON.

## Decisions

1. **The name is `approve-and-land`,** as lifecycle stage 14 in `contracts/wave0/README.md` and R5 decision 9 name it. Integration item 22 called it `molly-gate land`; the contract name wins.
2. **Landing needs a person's confirmation.** Moving a branch is not writing a decision, and nothing is appended to the log. But stage 14 is owned by a person, and without the confirmation the run loop or an agent could land any approved run at any time. Requiring `Person::confirm` keeps landing in the same class as the other person commands: it fails closed for an honest agent and is an honest-agent control against a forging one (R5 "Status"). `land` takes a `&Person`, which only the crate can make, and is `pub(crate)`, as are `prepare_landing_in` and `worktree::move_branch`. No other crate can move a branch through `molly-gate`.
3. **Landing writes no record.** The approval is the decision. Adding a record kind would change `log::KINDS` and what `show` and Merry read. git's reflog entry names the run, the approval and the person (`molly-gate approve-and-land: run <id> approval <id> by <name>`), and the commit carries `Molly-Run:` and `Molly-Approval:` trailers.
4. **The message and author come from flags, and empty values fail closed.** Nothing is inferred from git configuration, which the landing never reads (R5 decision 9). An empty or whitespace message, an empty name or email, or a name or email with a control character, `<` or `>` exits 2 at the command line and `LANDING_INVALID` from the library. The author is also the committer, as `landing_commit` sets it.
5. **The commit is built before the person confirms.** The person sees the exact commit id that will land. Building it writes only unreferenced objects into the repository; a refused confirmation leaves them for `git gc`.
6. **Hooks are off for `update-ref`** (`-c core.hooksPath=/dev/null`), so no `reference-transaction` hook runs during the move. git runs through `worktree.rs` `git_with`: cleared environment, `GIT_CONFIG_NOSYSTEM`, `GIT_CONFIG_GLOBAL=/dev/null`, `--no-replace-objects`, explicit `--git-dir` and `--work-tree`, and replace refs and grafts refuse first.
7. **The index and the work tree are left as they are.** After landing, the files on disk are the approved bytes, which the new commit holds, but the index still describes the old `HEAD`, so `git status` shows the landed files as staged changes back to the old content. The command says so on stderr: `git reset -q` makes the index match without touching files. Resetting the index for the person would write state that the approval does not cover.
8. **A branch moved after the check is a gate refusal, not a git failure.** The cause is the one a commit added after approval gives (`HEAD` is not the approved one), so it uses the same code.

## Tests

`CARGO_TARGET_DIR=<dir> cargo test -p molly-gate --offline`; the landing tests are in `src/adversarial.rs`:

| Test | What it shows |
| --- | --- |
| `the_approval_check_returns_the_record_it_verified` | `check_approval_record_in` returns the approval it checked, with the same `Pass` as `check_approval_in` |
| `a_clean_land_moves_the_branch_to_exactly_the_approved_bytes` | The branch moves to a commit whose parent is the approved `HEAD`, whose only changed path is the approved file with its bytes and mode `100755`, with the message, trailers and author given; the log is unchanged |
| `a_first_commit_lands_on_a_branch_with_no_commit` | A branch with no commit gets a root commit holding only the approved files |
| `a_commit_added_after_approval_refuses_the_land` | `APPROVAL_DIGEST_MISMATCH`, the branch stays where it is |
| `a_mode_changed_after_approval_refuses_the_land` | `APPROVAL_DIGEST_MISMATCH` naming the mode |
| `bytes_changed_after_approval_refuse_the_land` | `APPROVAL_DIGEST_MISMATCH` naming the file |
| `no_approval_refuses_the_land` | `HUMAN_APPROVAL_REQUIRED`, also when only another run is approved |
| `a_tampered_decisions_log_refuses_the_land` | `DECISION_LOG_INVALID`, command `molly-gate audit` |
| `a_branch_moved_after_the_check_is_left_where_it_is` | git refuses the three-argument `update-ref`; `APPROVAL_DIGEST_MISMATCH`; the branch keeps the other commit |
| `a_detached_head_has_no_branch_to_land_on` | `LANDING_BRANCH_UNKNOWN` |
| `a_land_needs_a_message_and_an_author` | `LANDING_INVALID` for each empty or malformed value |
| `an_agent_environment_cannot_land` (binary) | Exit 8 `AGENT_ENVIRONMENT` before anything is read |
| `a_land_without_a_message_or_author_is_a_usage_error` (binary) | Exit 2 |

`writing_commands_take_no_gate_home` now includes `approve-and-land`.

## Not done

- **No test runs the confirmation itself.** As with the other person commands, `Person::confirm` needs a real terminal; the tests call `land` with `Person::for_tests`.
- **Nothing calls `approve-and-land` from Merry or the run loop,** by design: it is a person's command. Merry can raise it as an ask with the command line filled in.
- **The separate agent user is not built.** [Agents as a separate macOS user](../separate-agent-user.md) lists what the gate must check once it exists. Until then landing, like every person command, is an honest-agent control: a same-user agent can run `git update-ref` itself.
- **No pushing.** Landing moves a local branch only.
