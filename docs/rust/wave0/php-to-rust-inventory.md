# PHP-to-Rust inventory of the parity-change lifecycle

Wave 0, agent 0B. Written 2026-12-21 against `main` at `703ad8e0`. Source plan: `/Users/mme/Downloads/parallel-build-plan.md`, sections "What Molly Rust has and lacks today" and "Wave 0".

Read first: `docs/rust/rebuild-plan.md` (the porting rules: port the PHP behavior exactly and prove it on a corpus the PHP code generated) and `docs/verification.md` (what must pass, and the reason codes a person reads).

## How to read the table

- **In Rust today?** starts with `yes`, `partial` or `no`. After it comes the crate and file that hold the Rust behavior. `partial` means the Rust code covers a subset, and the note says which part is missing.
- **Parity corpus** is a path to a corpus file that a PHP script generated, or to a golden file, or `none exists`. A PHP Pest test is named in the note as a behavior reference. It is not a corpus. Where a corpus generator is not in `scripts/parity/`, I say so.
- PHP line numbers come from `grep -n` or from reading the file. Test files were confirmed to exist with `ls` or `find`, but I did not open them. Anything I could not confirm is marked "not verified".
- Nothing was built or run. Every Rust statement is from reading source. Runtime behavior is not verified.

Abbreviations: `R:` is Rust, `P:` is PHP. Paths are repository-relative.

## Table

### A. Run loop, journal and durable execution

| Behavior | PHP file(s) | In Rust today? | Parity corpus | Note |
| --- | --- | --- | --- | --- |
| Run loop: retrieve, patch, verify, repair, conclude | `src/Actions/RunTask.php` `handle` (l.57); `src/Actions/GenerateChanges.php` `handle` (l.31); `src/Actions/EvaluateChanges.php` `handle` (l.23); `src/Actions/DecideRunCompletion.php` `handle` (l.46) | partial: `crates/molly-run/src/run.rs` `run` (l.33) dispatches `next::Action`; `crates/molly-run/src/next.rs` `next` (l.58) decides the step. Only the Milestone 1 subset is there. | none exists | The loop is fixed to one `agent.patch` stage plus `agent.repair`, one authorized file (see multi-file row). Queueing, workers, stop and the PHP verdict rules are not there. PHP behavior tests: `tests/Feature/RunTaskTest.php`, `tests/Feature/DecideRunCompletionTest.php`, `tests/Feature/EndOfRunTest.php` (names confirmed by `find`; not opened). |
| Run journal, append-only record of each step | `src/Journal/JournalWriter.php`; `src/Journal/JournalRenderer.php` `renderTask` (l.13) | yes for the run journal: `crates/molly-run/src/journal.rs` (`journal.jsonl`, hash-linked lines via `crates/molly-run/src/entry.rs`). The PHP markdown task-journal export is not ported. | none exists | Journal lines name the digest of the line before them (`journal.rs` header). The PHP renderer writes a different artifact. PHP tests: `tests/Feature/JournalLifecycleTest.php`, `tests/Feature/TaskJournalTest.php`. |
| Durable execution: lease, heartbeat, resume after a kill | `src/Actions/StartTask.php` `handle` (l.76); `src/Actions/EndInterruptedRuns.php`; `src/Actions/RecoverAbandonedTasks.php` | yes for lease and resume: `crates/molly-run/src/durable.rs` `Lease::acquire` (l.290), `start_heartbeat` (l.352), `check` (l.394), `release` (l.423). Resume through `molly-core run --run-id` (`crates/molly-core/src/main.rs`). | none exists | Rust tests named in `crates/molly-core/tests/durable_e2e.rs` and `resume_e2e.rs`. PHP tests: `tests/Feature/LeaseHeartbeatTest.php`, `tests/Feature/InterruptedRunTest.php`, `tests/Feature/EndInterruptedRunsTest.php`. |
| Queue, worker, retry of a task, stop | `src/Actions/QueueTask.php` `handle` (l.27); `src/Actions/RetryTask.php` `handle` (l.13); `src/Actions/StopTask.php` `handle` (l.18); `src/Actions/ManageWorker.php`; `src/Console/MollyWorkerCommand.php` | partial: retry exists only as a replay of the same `--run-id` (`molly-core` usage text in `crates/molly-core/src/main.rs`, l.15 to l.34). No queue, no worker, no stop command. | none exists | `molly-core` has no stop subcommand (`main.rs` l.63 to l.78 lists every command). |
| Workspace: isolated copy of a frozen base commit, symlink and submodule refusal | `src/Workspace/Directory.php`; `src/Workspace.php`; `src/Actions/ObserveCheckout.php` | partial: `crates/molly-run/src/revision.rs` `materialize` (l.85), `copy_commit` (l.107); `crates/molly-run/src/workspace.rs` `apply` (l.55), `verify` (l.71). Symlink and submodule refusal is in `revision.rs` (l.54). | none exists | PHP behavior tests: `tests/Feature/WorkspaceTest.php`, `tests/Feature/RelativeWorkspacePathTest.php`, `tests/Feature/WorkspaceGitBindTest.php`. |

### B. Independent verifier

| Behavior | PHP file(s) | In Rust today? | Parity corpus | Note |
| --- | --- | --- | --- | --- |
| Verifier pipeline: scope, clean apply, protected digest, required tests, then the rest | `src/Actions/VerifyChanges.php` `handle` (l.37) | partial: `crates/molly-verify/src/lib.rs` `verify` (l.191) runs the checks in the order its header lists (l.1 to l.15). It is a separate process through `molly-core verify`. | none exists | The PHP steps it lacks: Tarpit, Clever before and after, false green (see the next rows). Tests: `tests/Feature/VerifyChangesTest.php`, `tests/Feature/VerificationTest.php`. |
| Pest JUnit evidence and reason codes (`tests_failed`, `no_tests`, `no_assertions`, `tests_skipped_or_incomplete`, `test_timeout`, `junit_missing`, `junit_invalid`, `false_green`, `evidence_mismatch`) | `src/Actions/VerifyChanges.php` and `src/Actions/RecordRedBaseline.php` (both contain these codes, confirmed by grep) | partial: Pest and PHPUnit XML is read by `crates/molly-verify/src/xml.rs`, `cases.rs`, `required.rs`. Rust uses its own codes instead (`report_unreadable`, `test_run_unconfirmed`, `tests_not_confirmed`, `required_tests_not_run`, `timeout`), found by grep in `crates/molly-verify/src/`. The PHP names do not appear. | none exists | The mapping between the two sets of codes is not verified and would need its own table. Rust has `timeout` but not `test_timeout`. |
| False-green probe: replace one production file with a throwing stub and rerun the test | `src/Verification/FalseGreenVerifier.php` `handle` (l.25); `src/Actions/DetectFalseGreen.php` `handle` (l.89) | no. The string `false_green` appears nowhere in `crates/`. | none exists | PHP tests: `tests/Feature/FalseGreenDetectionTest.php`. |
| Sandbox: Landlock (Linux), Docker container, seatbelt (macOS) | `src/Execution/Landlock.php` (class l.8, `restrict` l.72); `src/Execution/Docker.php`; `src/Execution/Container.php`; `src/Actions/CheckSandbox.php` `handle` (l.21) | partial: seatbelt and darwin in `crates/molly-verify/src/contain.rs`, `contain/seatbelt.rs`, `contain/darwin.rs`. No Landlock and no container in `crates/` (grep returns nothing). | none exists | PHP tests: `tests/Feature/SandboxIsolationTest.php`, `tests/Feature/RunSandboxedTest.php`. |
| Completion gate and PASS decision | `src/Verification/CompletionGate.php` `evaluate` (l.11); `src/Actions/DecideRunCompletion.php` `handle` (l.46) | partial: the verdict comes from `molly_verify::Outcome` (`crates/molly-core/src/main.rs` l.202, l.368). `crates/molly-run/src/next.rs` ends the loop with a `Conclusion`. The loop never decides PASS. | none exists | PHP test: `tests/Feature/DecideRunCompletionTest.php`. |
| Verification receipts, one per verifier, written once | `src/Actions/RecordVerificationReceipts.php` `handle` (l.28) | partial: `crates/molly-run/src/bundle.rs` writes an evidence bundle of files and digests. There is no per-verifier receipt with `PASS`, `FAIL`, `REVIEW_REQUIRED` or `NOT_RUN` states. | none exists | PHP test: `tests/Feature/VerificationReceiptsTest.php`. |

### C. Workflow file

| Behavior | PHP file(s) | In Rust today? | Parity corpus | Note |
| --- | --- | --- | --- | --- |
| Stage `uses` kinds the workflow may name | none. P: no workflow file; stages are fixed in `src/Actions/RunTask.php`. | yes, five kinds only: `crates/molly-run/src/workflow.rs` `KNOWN_STAGES` (l.97 to l.103): `graph.retrieve`, `agent.patch`, `verification.independent`, `agent.repair`, `evidence.finalize`. | none exists | Fixture: `crates/molly-run/fixtures/m1/workflow.yaml`. Tests: `crates/molly-run/tests/workflow.rs`. |
| `Stage.model` (which local model a stage uses) | `config/molly.php` has no per-stage model. P: model settings are in `src/Settings/MollySettings.php` and `src/Agents/LocalOllama.php`. | partial: field at `crates/molly-run/src/workflow.rs` l.56. Read only for `agent.patch` (`Workflow::model`, l.125 to l.128). | none exists | Validation requires a model for `agent.patch` (l.233 to l.236). |
| `max_attempts` per stage | `config/molly.php` `max_attempts` (l.26) and `repair` `per_failure` (l.27 to l.28); `src/Models/Task.php` `attemptsUsed` (l.207) | partial: read for `agent.patch` and `agent.repair` and summed (`workflow.rs` `max_attempts`, l.155 to l.164). Used once, at `crates/molly-run/src/next.rs` l.81. | none exists | No per-task count across runs. That needs the attempt budget row below. |
| `retry_to` (named stage to go back to) | the repair loop is in `src/Actions/RunTask.php`; the target is fixed by code, not by a named field | no, parsed and validated only: field at `workflow.rs` l.67; validation at l.309 to l.335. Nothing reads it. The module header says so (l.5 to l.7: "nothing reads them yet"). | none exists | The fixture uses it (`m1/workflow.yaml`, the `repair` stage). |
| `when` (condition on a stage) | none | no, parsed only: field at `workflow.rs` l.66. Nothing reads it (the same header). | none exists | |
| `requires` (for example `evidence.finalize` requires `verification.passed`) | none | partial: enforced by validation (`workflow.rs` l.230 to l.233), not by the run. | none exists | |
| Agent profile per stage (tools, write paths, token cap, schema) | `src/Agents/ChangeWriter.php` `schema` (l.37 to l.45) holds the output schema; no profile type | no. `Stage` (`workflow.rs` l.53 to l.70) has no profile fields. | none exists | This is the R7 work. |

### D. Context pack, token accounting and model identity

| Behavior | PHP file(s) | In Rust today? | Parity corpus | Note |
| --- | --- | --- | --- | --- |
| Context pack: which files the model sees, and why others were dropped | `src/Actions/GenerateChanges.php` `handle` (l.31 to l.42, which builds the allowed files and the knowledge packs); `src/Agents/ChangeWriter.php` | partial: `crates/molly-run/src/pack.rs` `retrieve` (l.27), `choose` (l.101), `unseen_tests` (l.188); `crates/molly-run/src/knowledge.rs` (frozen evidence pack); `crates/molly-knowledge/src/context_pack.rs`. | `crates/molly-knowledge/tests/fixtures/three_graph_golden_expected.json` for the three-graph pack; generator not verified. | The PHP prompt also carries Laravel, NativePHP and Tarpit knowledge (`GenerateChanges.php` l.40 to l.42). Rust has no Tarpit builder. |
| Token and request accounting per attempt | not verified in detail. Closest PHP files: `src/Usage/ClaudeCodeUsageCollector.php`, `src/Usage/OllamaUsageCollector.php`. | yes, per run: `crates/molly-run/src/accounting.rs` `attempts` (l.14), `summary` (l.50), `accounting` (l.113). The run output carries `prompt_tokens` and `completion_tokens` (`crates/molly-core/src/main.rs` l.360 to l.361). | none exists | Tier is not recorded per attempt. R7 adds that. |
| Model identity per request (Ollama version, digest, VRAM) | `src/Actions/RecordModelIdentity.php` `handle` (l.22); `tests/Feature/ModelIdentityTest.php` | no. No `api/version`, `api/ps` or `api/show` call in `crates/` (grep returns nothing). | none exists | |

### E. Model providers

| Behavior | PHP file(s) | In Rust today? | Parity corpus | Note |
| --- | --- | --- | --- | --- |
| Local Ollama provider: warm-up, generate, `keep_alive`, loopback only | `src/Agents/LocalOllama.php` `prompt` (l.56) | yes: `crates/molly-run/src/model.rs` `warm` (l.62), `ask` (l.71), `check_local_model_url` (l.20). Errors name `ollama pull` (`request_error`, l.50). | none exists | `check_local_model_url` enforces the local-only rule. See the Claude row. |
| Amp provider | `src/Agents/AmpResponse.php` `prompt` (l.18) | no | none exists | Not in the plan's table. |
| Claude provider (Anthropic API or Claude Code) | no Claude model provider in `src/`. `src/Usage/CredentialedProviders.php` l.24 to l.27 names `anthropic-api` for usage only. | no. Blocked as written: `crates/molly-run/src/workflow.rs` l.197 to l.198 refuse any workflow whose `runtime.inference` is not `local-only`, and `model.rs` l.12 to l.20 refuse any endpoint that is not loopback http. | none exists | A Claude adapter needs those two rules changed. That is a decision, not a port. |
| Model readiness and install | `src/Actions/CheckModelReadiness.php`; `src/Actions/InstallModel.php`; `src/Agents/ReadinessCheck.php` | partial: a failed warm-up ends the run as `local_model_unavailable` and `warmup_failed` (`crates/molly-run/src/next.rs`, `not_run` call after the warm-up check). No install step. | none exists | |
| Model fit and admission (memory headroom) | `src/ModelFit/AdmissionPolicy.php`; `src/ModelFit/MachineFacts.php`; `src/ModelFit/ModelFitRecommender.php` | no | none exists | Not in the plan's table. |

### F. Multi-file edits and tier routing

| Behavior | PHP file(s) | In Rust today? | Parity corpus | Note |
| --- | --- | --- | --- | --- |
| Edits to more than one file in one candidate (MME-9364) | `src/Actions/GenerateChanges.php` `validateProposal` (l.78; loop over `$result['files']` at l.92); `src/Agents/ChangeWriter.php` files schema (l.41); `config/molly.php` `max_files` (l.24, value 8) | no. Apply writes to one file: `crates/molly-run/src/run.rs` l.103 uses `authorized_files[0]`. The prompt names only `authorized_files[0]` (`crates/molly-run/src/prompt.rs` l.17, l.51, l.188). The model reply is one code string (`crates/molly-run/src/next.rs` l.27, `Apply { code: String }`). | none exists | The verifier side already reads every changed path from `git apply --numstat -z` (`crates/molly-verify/src/lib.rs` header, and `scope.rs`). The gap is in the loop. |
| Tier routing: which work goes to which model tier | none for tiers. `src/Usage/RoutingAdvisor.php` `advise` (l.20) and `hint` (l.52 to l.70) rank providers. | no. `crates/molly-settings/src/settings.rs` l.15 has only the `usage` defaults (`allow_metered` false). | none exists | Agrees with the plan: the advisor ranks providers, not tiers. |
| Provider usage collection and availability | `src/Usage/UsageCollector.php`; `src/Usage/ClaudeCodeUsageCollector.php`; `src/Usage/OllamaUsageCollector.php`; `src/Usage/CredentialedProviders.php`; `src/Usage/UsageSnapshotStore.php` | no. Only the `usage` defaults in `molly-settings`. | none exists | PHP test: `tests/Feature/Usage/ProviderUsageTest.php`. Not in the plan's table. |

### G. Human gates, test lock and decisions

| Behavior | PHP file(s) | In Rust today? | Parity corpus | Note |
| --- | --- | --- | --- | --- |
| Protected test: record its digest, reject a proposal that touches it, fail if it changes on disk | `src/Actions/DigestTaskFiles.php` `handle` (l.20) and `of` (l.35); `src/Actions/VerifyChanges.php` | partial: `crates/molly-verify/src/protected.rs` `digests` (l.62) and `changed` (l.77); `crates/molly-run/src/setup.rs` freezes the task and workflow digests (l.204). | none exists | Not verified: that each attempt restores the locked test first, as `src/Actions/RestoreTaskBaseline.php` `handle` (l.51) does. |
| Lock a test (`molly:lock-test --approve`) | `src/Actions/LockProtectedTest.php` `handle` (l.26); `src/Console/MollyLockTestCommand.php` | no | none exists | PHP tests: `tests/Feature/LockProtectedTestTest.php`, `tests/Feature/LockTestCommandTest.php`, `tests/Feature/TestLockRecordTest.php`. |
| RED baseline: run the locked test once and classify it | `src/Actions/RecordRedBaseline.php` `handle` (l.109), `check` (l.123), `classify` (l.186). Classes: `missing_behavior`, `bootstrap_error`, `already_passing`, `not_recorded`. | no | none exists | The classifier is 469 lines of PHP. PHP tests: `tests/Feature/RedBaselineTest.php`, `tests/Feature/RedBaselineIsolationTest.php`. |
| Authored-test check (`AUTHORED_TEST_BROKEN` refuses a lock) | `src/AuthoredTestBroken.php`; `src/Verification/PestTestAuthoring.php` (`assertAcceptable` l.16, `issues` l.31); `src/Verification/PestAssertionHints.php` | no | none exists | PHP tests: `tests/Unit/PestTestAuthoringTest.php`, `tests/Unit/PestAssertionHintsTest.php`. |
| Approve the verified change (human `--approve`) | `src/Actions/ApproveTask.php` `handle` (l.17); `src/Console/MollyApproveCommand.php` | no | none exists | Refuses without `--approve` (`ApproveTask.php` l.19 to l.20). PHP tests: `tests/Feature/NeedsYouApprovalTest.php`, `tests/Feature/HumanDecisionTest.php`. |
| Record a decision (human decisions log) | `src/Actions/RecordProjectDecision.php` `handle` (l.16); `src/NeedsYou/Decisions.php` `record` (l.46); `src/Console/MollyDecideCommand.php` | no as a human gate. `crates/molly-knowledge/src/work_graph.rs` models "decisions" as graph nodes (module header, l.1 to l.5) but nothing writes a person's decision. | none exists | PHP test: `tests/Feature/ProjectDecisionTest.php`. |

### H. Failure fingerprint and attempt budgets

| Behavior | PHP file(s) | In Rust today? | Parity corpus | Note |
| --- | --- | --- | --- | --- |
| Failure fingerprint: digest of failing verifiers, error code, Pest reason, failing tests, blocking Tarpit codes | `src/Actions/FingerprintRunFailure.php` `handle` (l.21); helpers `normalize` (l.60) and `sorted` (l.69) | no. The Rust loop uses only a prompt digest to spot no progress (`crates/molly-run/src/feedback.rs` `no_progress`, l.83 to l.85). | none exists | The PHP fingerprint is already on `main`. The plan says "No fingerprint" without noting it. Its digest is `sha256` of `json_encode(..., JSON_UNESCAPED_SLASHES)`, so a Rust port must match that byte encoding. The fingerprint's own PHP tests are not listed in the plan. `tests/Unit/CodedMessageTest.php` and `tests/Feature/RepairBudgetTest.php` name it (grep); not opened. |
| Attempt budget per task across runs (`molly.max_attempts`, lock boundary, seam checks excluded) | `src/Actions/ReadTaskAttempts.php` `handle` (l.22); `src/Contracts/AttemptRefusal.php`; `src/Models/Task.php` `attemptsUsed` (l.207) | partial: per-run limit only (`crates/molly-run/src/next.rs` l.81). No count across runs and no lock boundary. | none exists | PHP tests: `tests/Feature/AttemptLimitTest.php`, `tests/Feature/AttemptRuleTest.php`, `tests/Feature/AttemptsAfterTestLockTest.php`, `tests/Feature/ReadTaskAttemptsTest.php`. |
| Repair budget per failure fingerprint (`molly.repair.per_failure`, default 3) | `config/molly.php` l.27 to l.28; `src/Actions/RecommendTaskNextStep.php` (refusal at l.88) | no | none exists | PR #225 (draft) changes this in PHP. `tests/Feature/RepairBudgetTest.php`. |
| Draft PR #225 | not a file on `main`. Changes `src/Actions/RecommendTaskNextStep.php`, `src/Models/Task.php`, `src/Seams/SeamProgress.php` and others, and `crates/molly-run/tests/next.rs` (checked with `gh pr diff`). | n/a | n/a | Its Rust test change asserts that each attempt has one verification. It adds no Rust behavior. |

### I. Tarpit model review and Clever measurements

| Behavior | PHP file(s) | In Rust today? | Parity corpus | Note |
| --- | --- | --- | --- | --- |
| Tarpit model review: seven checks A to G, with findings classified essential, pragmatic or accidental and severity blocking or warning | `src/Agents/TarpitReviewer.php` (class l.10, `instructions` l.14 to l.26, `schema` l.29 to l.51); `src/Actions/ReviewChanges.php` `handle` (l.21), `passed` (l.52 to l.57) | no. No "tarpit" in any crate source. | none exists | `ReviewChanges::passed` blocks only on a `blocking` finding (l.55). Callers: `RunTask.php` l.201, `EvaluateChanges.php`, `CheckModelReadiness.php` l.137. PHP test: `tests/Unit/TarpitReviewerSchemaTest.php`. |
| Tarpit check F measurement (functions over 40 lines, files over 400, nesting over 3, duplicate blocks over 5) | the thresholds are written in `src/Agents/TarpitReviewer.php` l.23. The measurement is not on `main`. | no | none on `main`. PR #158 adds `src/Complexity/Structure/*` and its tests (`gh pr diff 158 --name-only`). | PR #158 is open, not a draft, base `main`. PR #159 is open, base is #158's branch, and it changes `src/Agents/TarpitReviewer.php` and `src/Actions/ReviewChanges.php` (`gh pr diff 159 --name-only`). |
| Clever line counts | `src/Complexity/Clever.php`; `src/Complexity/Support/LineClassifier.php` | yes for the line classifier: `crates/molly-complexity/src/line_classifier.rs` (`count_lines`), exposed as `molly-core clever line-count` (`crates/molly-core/src/main.rs` l.71). | `resources/parity/line-classifier/expected.json` with `resources/parity/line-classifier/cases/`; generator `scripts/parity/line-classifier.php`; read by `crates/molly-complexity/tests/php_parity.rs`. | |
| Clever git helpers: name-only log parser and git status | `src/Complexity/Support/NameOnlyLogParser.php`; `src/Complexity/Support/GitStatus.php` (the port header names it) | yes: `crates/molly-complexity/src/name_only_log.rs` (`aggregate_name_only_log`) and `crates/molly-complexity/src/git_status.rs` (`GitStatus`). | `crates/molly-complexity/tests/name_only_log.rs` and `git_status.rs`; no generated corpus found. | Helpers only. They are not the probes below. |
| Clever probes: owned-diff, welds, lonely-files, hotspots | `src/Complexity/Probes/OwnedDiffProbe.php`; `src/Complexity/Probes/WeldedCallSitesProbe.php`; `src/Complexity/Probes/LonelyFilesProbe.php`; `src/Complexity/Probes/HotspotsProbe.php` | no | none exists | The plan says Clever "line counts only". That matches the probes, but the helpers above are also ported. |

### J. Needs-you inbox, tasks UI, plans, tickets, stories and hand-offs

| Behavior | PHP file(s) | In Rust today? | Parity corpus | Note |
| --- | --- | --- | --- | --- |
| Needs-you inbox: asks, approvals, plans and tickets in one list | `src/Actions/ReadNeedsYou.php` `handle` (l.36), `count` (l.59), `find` (l.65); `src/NeedsYou/Decisions.php` | no | none exists | PHP tests: `tests/Feature/NeedsYouTest.php`, `tests/Feature/NeedsYouIsolationTest.php`. Agrees with the plan. |
| Tasks UI: list, show, run page | `src/Actions/ListTasks.php`; `src/Actions/ShowTask.php`; `src/Actions/ShowRun.php` `handle` (l.12); `src/Livewire/` | partial: a read-only run view, `crates/molly-core/src/dashboard.rs` (module header), served by `molly-core serve` (`crates/molly-core/src/main.rs` l.27 usage). Runs only, no tasks, no plans, no tickets. | none exists | The plan says "PHP only". The run view is already in Rust. |
| Plans: create, read, answer, suggest | `src/Actions/CreatePlan.php`; `src/Actions/ListPlans.php`; `src/Actions/AnswerPlan.php` `handle`; `src/Mcp/MollyPlan.php` | no. `crates/molly-run/src/plan.rs` is the run's internal input struct (module header, l.1 to l.3), not saved plans. | none exists | |
| Tickets: Linear snapshot and ticket graph | `src/Tickets/LinearSnapshot.php`; `src/Tickets/TicketGraph.php` | partial: `crates/molly-run/src/tracker.rs` is an opt-in Linear adapter that posts journal comments (MME-9531, module header, and `--tracker linear` in `crates/molly-core/src/main.rs`). `crates/molly-knowledge/src/work_graph.rs` keeps Linear keys as metadata (module header). | none exists | The plan says "PHP only". The Rust tracker posts to Linear today when enabled. |
| Create a task from a story (acceptance criteria and scope from a model) | `src/Actions/CreateTaskFromStory.php` `handle` (l.31); `src/Console/MollyStoryCommand.php` | no | none exists | PHP tests: `tests/Feature/StoryFlowTest.php`, `tests/Feature/StoryPrintedCommandsTest.php` (names only). Not in the plan's table. |
| Hand-off: write and accept a hand-off envelope | `src/Actions/HandOffTask.php` `handle` (l.31); `src/Actions/AcceptHandoff.php`; `src/Contracts/HandoffEnvelope.php`; `src/Console/MollyHandoffCommand.php` | no. The only "handoff" in `crates/molly-run/src/workflow.rs` is a doc comment pointing at a December 6 document. | none exists | PHP tests: `tests/Feature/HandoffTest.php`, `tests/Feature/HandoffIsolationTest.php`. Not in the plan's table. The Merry `handoff.json` contract is 0A's work. |
| Pull request body, PR-opened and merged records | `src/Actions/ComposePullRequestBody.php` `handle` (l.15); `src/Actions/RecordPullRequestOpened.php`; `src/Actions/RecordMerged.php`; `src/Actions/PublishGitHubIssueStatus.php` | no | none exists | Not in the plan's table. |
| Commit review | `src/Actions/ReviewCommit.php` `handle` (l.16) | no | none exists | Not in the plan's table. |
| Pest TODO generation from a GitHub issue | `src/Actions/GeneratePestTodos.php`; `src/Actions/ImportGitHubIssue.php` | no | none exists | Lifecycle-adjacent. Not in the plan's table. |

### K. Redaction, settings and the MCP and command surface

| Behavior | PHP file(s) | In Rust today? | Parity corpus | Note |
| --- | --- | --- | --- | --- |
| Secret redaction: environment values, token shapes, secret-named settings keys, `.env` parsing | `src/Redaction/SecretRedactor.php` (class l.24; `text` l.106; `value` l.112; `settings` l.121); `src/Redaction/RedactedJson.php`; `src/Redaction/RedactsPrompt.php` | yes: `crates/molly-redaction/src/lib.rs`, `dotenv.rs`, `strtr.rs`. The run evidence goes through it (`crates/molly-run/src/bundle.rs`, l.20). | `resources/parity/redaction/cases.json` and `resources/parity/redaction/expected.json`; generator `scripts/parity/redaction.php`; read by `crates/molly-redaction/tests/php_parity.rs` and `tests/Unit/SecretRedactorParityTest.php`. | The plan omits this row. `docs/rust/rebuild-plan.md` says the PHP side is not yet calling Rust. |
| Settings: defaults, merge, store path | `src/Settings/MollySettings.php`; `src/Actions/GetMollySettings.php`; `src/Actions/UpdateMollySettings.php` | partial: `crates/molly-settings/src/settings.rs` (defaults, l.15), `store_path.rs`, `settings_merge.rs` | `crates/molly-settings/tests/settings_goldens.tsv`, generated by `crates/molly-settings/tests/settings_goldens.php` | `crates/molly-run/Cargo.toml` does not depend on `molly-settings`, so the run loop does not read these settings. |
| JSON encoding and decoding of PHP values (the digests above depend on it) | PHP `json_encode` and `json_decode` in the files above | partial: `crates/molly-phpjson/src/` (`encode.rs`, `decode.rs`, `array.rs`, `float.rs`) | `crates/molly-phpjson/tests/goldens.tsv`, generated by `crates/molly-phpjson/tests/goldens.php` | Not a dependency of `molly-run` or `molly-verify` (their `Cargo.toml` files do not list it). A fingerprint port would need it. |
| MCP server: the nine PHP tools (task, verify, plan, seam, seam read, guide, knowledge, connections, lesson) | `src/Mcp/MollyTask.php` (l.31), `MollyVerify.php`, `MollyPlan.php`, `MollySeam.php`, `MollySeamRead.php`, `MollyGuide.php`, `MollyKnowledge.php`, `MollyConnections.php`, `MollyLesson.php`; server `src/Mcp/MollyServer.php` | partial: `crates/molly-mcp/src/` serves three read-only tools, `molly_engineering_retrieve`, `molly_engineering_check`, `molly_engineering_read_source` (`crates/molly-mcp/src/engineering.rs` l.43 to l.48). `crates/molly-mcp/src/tool_descriptors.rs` has descriptors for `molly_guide`, `molly_connections`, `molly_knowledge`, and `input_schema` is `todo!` (l.44). | `crates/molly-mcp/tests/engineering_mcp.rs`, `crates/molly-mcp/tests/tool_descriptors.rs` | The plan's "retire molly-mcp for this use" decision would leave no Rust MCP path for the task tools. None of the task tools exist in Rust. Tests: `tests/Feature/McpToolsTest.php`, `tests/Feature/McpTaskReferencesTest.php`. |
| `molly-core` commands and exit codes | the PHP commands under `src/Console/` (for example `MollyRunCommand.php`, `MollyVerifyCommand.php`, `MollyShowCommand.php`) | yes for the commands below; see the next table | `resources/contracts/molly-core/` (schemas); `molly-core capabilities --json` prints the corpus SHA-256 (`crates/molly-core/src/contract.rs` l.78 and l.85) | Covered in the command table below. |

## molly-core commands and exit codes (read from `crates/molly-core/src/main.rs`)

| Command | Purpose | Exit codes | Source |
| --- | --- | --- | --- |
| `molly-core --version` | Version | 0 | main.rs l.63 |
| `molly-core capabilities --json` | Capabilities and corpus SHA-256 | 0 | main.rs l.64; contract.rs l.78, l.85 |
| `molly-core call` | One `molly-core/1` request on stdin, one result on stdout | 0 ok, 1 error, 3 unsupported (`Status::exit_code`) | main.rs l.65 to l.69; contract.rs l.52 to l.58 |
| `molly-core clever line-count --profile <p> <path or ->` | Line counts | 0 | main.rs l.71, l.114 |
| `molly-core verify --repo --base --candidate-base --task --diff --out` | Independent verifier in its own process; writes `verdict.json` | 0 PASS, 1 FAIL, 3 NOT_RUN or REVIEW_REQUIRED (`Outcome::exit_code`, `crates/molly-verify/src/outcome.rs` l.48 to l.54) | main.rs l.72, l.202 |
| `molly-core run --task --workflow --evidence [--ollama] [--run-id] [--state] [--lease-ttl-ms] [--tracker linear ...] [--demo]` | Run loop | 0 PASS, 1 FAIL, 3 NOT_RUN or REVIEW_REQUIRED; 4 when another live process holds the lease or this one lost it (main.rs l.337 to l.349; l.368) | main.rs l.73, l.330 to l.394 |
| `molly-core show <run-id> [--state] [--evidence] [--json]` | One persisted run | 0 (not verified beyond the return at main.rs l.427) | main.rs l.74, l.411 |
| `molly-core serve [--state] [--evidence] [--port 8790] [--addr]` | Read-only loopback dashboard | not verified | main.rs l.75, l.438 |
| `molly-core knowledge pack --request` | Three-graph evidence pack, read only | 0 ok, 3 blockers, 1 input error, 2 usage | main.rs l.76, l.82 to l.88 |
| `molly-core ask --request` | Ask pack and abstention check, read only | 0 grounded, 3 abstained or rejected, 1 input error, 2 usage | main.rs l.77; usage text |
| any unknown command or bad flag | Usage message | 2 | main.rs l.50 to l.53 |
| any read or write error | Message on stderr | 1 | main.rs l.54 to l.57 |

Exit 4 is documented in `docs/rust/durable-local.md` (l.13) and `docs/rust/linear-tracker.md` (l.55). It is not in `docs/verification.md` or `docs/rust/rebuild-plan.md`.

## molly-mcp exit codes

`molly-mcp --version` and `--help` exit 0; `tools --json` exits 0 (`crates/molly-mcp/src/main.rs` l.26 to l.45). A bad argument, a repeated argument or a missing value exits 2 (l.88 to l.98). `serve` returns its own code, and an I/O failure exits 1 (l.104 to l.108).

## M. The plan's table, row by row

| Plan row | Verdict | Evidence |
| --- | --- | --- |
| Run loop, journal, durable execution: "Yes, `crates/molly-run`", work "None" | **Partly right.** The journal and lease are yes. The loop is the Milestone 1 subset, so "None" is wrong. | see A |
| Independent verifier: "Yes, `crates/molly-verify`", work "None" | **Partly right.** The pipeline is there. False green, Landlock, and PHP reason-code parity are not. | see B |
| Workflow file: model, `max_attempts`, `retry_to`, `when`: "Yes" | **Partly right.** `model` and `max_attempts` are read. `retry_to` and `when` are parsed and never read. | see C; `workflow.rs` l.5 to l.7 |
| Context pack, token accounting: "Yes" | **Right.** Both exist, `pack.rs` and `accounting.rs`. The PHP Tarpit knowledge in the prompt is missing. | see D |
| Model provider: "Ollama only, `model.rs`", work "New: Claude" | **Right on Ollama.** Adding Claude is blocked by the local-only rule. The plan does not mention that rule. | see E; `workflow.rs` l.197 to l.198; `model.rs` l.12 to l.20 |
| Edits to more than one file (MME-9364): "No" | **Right, with a correction.** MME-9364's Linear title is "Support bounded source edits instead of full-file model replacements" (`docs/rust/ticket-graph.md` l.71). The gap is the loop, not the verifier. | see F; `run.rs` l.103 |
| Tarpit model review: "No. `molly-complexity` has Clever line counts only" | **Right on Tarpit, partly wrong on Clever.** `molly-complexity` also has the name-only log parser and git status ports. | see I |
| Lock a test, RED baseline, approve a file digest, record a decision: "No" | **Right.** A decision node exists in the work graph, but no person's decision can be recorded. | see G |
| Failure fingerprint and attempt budgets: "No fingerprint; draft PR #225 covers budgets in PHP" | **Right on Rust.** Wrong that PHP has no fingerprint: `src/Actions/FingerprintRunFailure.php` is on `main`. PR #225 is a draft, as `gh pr view` shows. | see H |
| Tier routing: "No. PHP `RoutingAdvisor` ranks providers, not tiers" | **Right.** | see F; `src/Usage/RoutingAdvisor.php` l.20 to l.70 |
| Needs-you inbox, tasks UI, plans, tickets: "PHP only", "Not ported" | **Partly wrong.** Needs-you and plans are PHP only. The tasks UI has a read-only run view in Rust, and tickets have an opt-in Linear tracker in Rust. | see J |

## Where the plan's table is wrong or incomplete

1. **Run loop row: "None" is too strong.** The Rust loop is the Milestone 1 subset. It runs one `agent.patch` stage and one repair stage on one authorized file (`crates/molly-run/src/next.rs` l.81; `run.rs` l.103). Queue, worker, stop, and PHP's run lifecycle are not there (`src/Actions/QueueTask.php` l.27, `StopTask.php` l.18, `RetryTask.php` l.13). Work is needed.
2. **Independent verifier row: "None" is too strong.** `false_green` appears nowhere in `crates/` (grep). The PHP probe is `src/Verification/FalseGreenVerifier.php` l.25. Landlock is absent from `crates/`, while `src/Execution/Landlock.php` exists. Rust uses its own reason codes (`crates/molly-verify/src/`), not the PHP ones in `src/Actions/VerifyChanges.php`. Work is needed.
3. **Workflow row: "Yes" is partly right.** `workflow.rs` l.5 to l.7 says "nothing reads" `when` and the runtime fields. `retry_to` is validated (l.309 to l.335) and never executed. The plan should say the loop ignores both.
4. **Model provider row: the plan does not state the blocker.** `workflow.rs` l.197 to l.198 refuse any workflow with `inference` other than `local-only`. `model.rs` l.12 to l.20 refuse any endpoint that is not a loopback http address. A Claude provider cannot run under the current rules without changing them. That turns the plan's decision 2 into a prerequisite of R1.
5. **MME-9364 row: the ticket title is narrower than the plan says.** `docs/rust/ticket-graph.md` l.71 titles it "Support bounded source edits instead of full-file model replacements". The plan calls it "Edits to more than one file". Both are in the ticket's scope in practice, but the plan should quote the title. PHP already supports up to eight files (`config/molly.php` l.24, `GenerateChanges.php` l.92).
6. **Tarpit row: partly wrong on Clever.** `crates/molly-complexity/src/` also has `name_only_log.rs` and `git_status.rs`. The plan's "line counts only" is wrong for the helpers, right for the probes.
7. **Tarpit check F: where it is.** The plan says "open PRs #158 and #159 on check F". That is right. PR #158 is PHP measurement under `src/Complexity/Structure/`, not Rust. PR #159 wires it into `src/Agents/TarpitReviewer.php` and `src/Actions/ReviewChanges.php`. PR #159 is stacked on #158's branch (`gh pr view 159`). Both are open.
8. **Failure fingerprint row: PHP already has one.** `src/Actions/FingerprintRunFailure.php` is on `main` (l.15 to l.58). "No fingerprint" means no Rust fingerprint. The Rust port must match its `json_encode` digest bytes.
9. **Tickets row: "PHP only" is wrong.** `crates/molly-run/src/tracker.rs` posts journal comments to Linear when `--tracker linear` is given (`crates/molly-core/src/main.rs`). `crates/molly-knowledge/src/work_graph.rs` models tickets as external keys.
10. **Tasks UI row: "Not ported" is partly wrong.** `crates/molly-core/src/dashboard.rs` is a read-only run dashboard served by `molly-core serve`.
11. **Needs-you row: agrees.** `src/Actions/ReadNeedsYou.php` is the PHP inbox. No Rust equivalent exists.
12. **Plan's table is missing lifecycle rows.** These are in the PHP lifecycle and are not in the plan's table: secret redaction (Rust done, corpus exists); false green; sandbox isolation (Landlock, container); RED baseline classifier; authored-test check; model identity; story-to-task; hand-off envelope; PR body and PR records; commit review; model fit and admission; provider usage collectors; Amp provider; verifier receipts; settings. Each is in a table row above.
13. **Plan's MCP surface is not in the table.** Nine PHP MCP tools; three read-only Rust tools. `molly-mcp`'s descriptor `input_schema` is a `todo!` (`crates/molly-mcp/src/tool_descriptors.rs` l.44).
14. **Parity corpora: the plan does not mention them.** Only two corpora exist in `resources/parity/`: `line-classifier` and `redaction`. Others exist as golden files: `crates/molly-phpjson/tests/goldens.tsv`, `crates/molly-settings/tests/settings_goldens.tsv`, `crates/molly-seams/tests/canonical_goldens.tsv`. The lifecycle has no corpus for the verifier, the loop, the fingerprint, the budgets, the Tarpit review or the gates.

## Decisions made by 0B

1. The plan is at `/Users/mme/Downloads/parallel-build-plan.md`. The coordinator's note said it was in Downloads, so I used that path.
2. A row is `partial` when Rust has the module but the PHP behavior is not fully covered. `yes` means the lifecycle behavior is covered, not only that a file has a similar name.
3. "Parity corpus" lists a file only when it is generated by a script in `scripts/parity/` or a `*_goldens.php` generator next to it. A PHP Pest test is listed as a behavior reference, marked as such. Anything else is "none exists".
4. For PHP test files I confirmed existence with `ls` or `find` and did not open them. The note says so.
5. Draft PR #225 and PRs #158 and #159 were read with `gh pr view` and `gh pr diff --name-only`, read only. I opened the Rust test hunk of #225 (`crates/molly-run/tests/next.rs`). I did not read the full PHP diffs.
6. Exit code 4 is listed because the code emits it (`crates/molly-core/src/main.rs` l.349) and `docs/rust/durable-local.md` l.13 documents it. The two rebuild docs the plan names do not.
7. I did not build, test or run anything. This is a read-only inventory.
8. The table keeps the plan's wording where the plan is right, and marks where it is not.
9. I did not change code, push, open a PR or merge. The only file is this one.

## Not verified

- Runtime behavior of any Rust or PHP path. Nothing was executed.
- The exact PHP test contents named in the notes. Existence only.
- Whether `crates/molly-knowledge/tests/fixtures/three_graph_golden_expected.json` came from PHP. No generator was found.
- Whether each attempt restores the locked test before running, as `src/Actions/RestoreTaskBaseline.php` does.
- The mapping from PHP reason codes to Rust reason codes. The table is not in the code.
- The plan's "Lifecycle of a parity change" artifact, which is not in this repository.
- Whether `crates/molly-complexity/tests/name_only_log.rs` and `git_status.rs` compare against PHP output. No generator was found.
- Whether `molly-core serve` returns exit 0 in every case (only the success return was read).
- The exact PHP token accounting path. Closest files are listed without confirmation.
