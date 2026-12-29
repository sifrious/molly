# Glossary

Terms you will meet in Molly's reports and pages, with what they mean in practice.

## Work

| Term | Meaning |
| --- | --- |
| Task | A saved request: what should change, the files the agent may edit, and the Pest test that proves it. |
| Run | One attempt at a task, with its own status, evidence, and receipts. Retrying makes a new run. |
| Attempt limit | How many runs a task may make, three by default. Counted from the test lock onward when a task wrote its own test. |
| Workspace | The checkout the task edits. Usually the application itself; `--workspace` names another. |
| File scope | The files a proposal may touch. The protected test is never in it. |
| Nickname | A readable name for a task, such as `ready-check`. The UUID stays the stable identifier. |
| Plan | Saved answers to five planning questions. It does not write code. |
| Display status | The task's state including human decisions: `awaiting_approval`, `approved`, `handed_off`, `merged`. |

## Verification

| Term | Meaning |
| --- | --- |
| Protected test | The required Pest file. Molly locks its digest and rejects any proposal that changes it. |
| Test lock | Your approval of a test the agent wrote, recorded by `molly:lock-test`. From then on the file is protected. |
| Verifier | One required check: `pest`, `tarpit`, `parallel_join`, or `false_green`. |
| Policy and failure action | Whether a verifier is required, and what happens when it fails (retry or fail). Both are in `config/molly.php`. |
| Receipt | The saved outcome of one verifier for one run, under `.molly/receipts/`. States are `PASS`, `FAIL`, `REVIEW_REQUIRED`, and `NOT_RUN`. |
| False green | A passing test report that did not name the required file, or a test that still passes when the code is broken. Fails the run. |
| Tarpit review | Seven questions the model answers about the changed files. Only an unresolved accidental finding blocks completion. |
| Finding | One Tarpit result: check, file, line, problem, recommendation, classification, severity. |
| Essential, pragmatic, accidental | How a finding is classified. Essential is required by the request, pragmatic is a documented trade-off, accidental can be removed. |
| Clever | The bundled measurements Molly records before and after a change. Numbers, not a score. |
| Evidence | Everything saved with a run: test output, findings, measurements, hashes, timings. |

## Files and records

| Term | Meaning |
| --- | --- |
| Visual task origin | A frozen, versioned sidecar linking selected pin and comment revisions to an existing standalone task. A trusted caller binding checks identity and scope. Intake starts no execution and grants no permission. `crates/molly-run/src/visual.rs`, `docs/visual-origin.md`. |
| Source snapshot | The path and SHA-256 hash of each selected file at one moment. No source is stored. |
| Component | A selected Livewire class or view, or a Blade component or view, identified as `component:` plus its path. |
| Journal | `.molly/journal/TASK_UUID.md`, a Markdown export of one task. `.molly/JOURNAL.md` covers the workspace, as of the last `molly:journal --project`. |
| Decision | A Markdown record under `docs/decisions/` written by `molly:decide`. Project memory you commit. |
| Conversation | The saved messages between Molly and the agent for one run, under `~/.molly/conversations/`. |
| Effective config | The settings a run used, saved with the run when it was created. |

## Agents

| Term | Meaning |
| --- | --- |
| Agent | The model that proposes changes and answers the Tarpit review: Ollama or Amp. |
| Laravel AI | The package Molly uses to talk to Ollama and, for Jev, to TypeSafe. |
| Jev | TypeSafe's classification model. Molly may ask it one bounded question for advice, a plan suggestion, or a commit review. Off by default. |
| Jev gate | The single switch, `MOLLY_JEV_ENABLED`, and the states doctor reports: `disabled`, `unavailable`, `unconfigured`, `ready`. |
| MCP server | Molly's local stdio server for editors and chat clients. No HTTP route. |
| Sandbox | Landlock plus private user and network namespaces around the writer and Pest on Linux. |
| Fit decision | What `molly:preflight` concludes about this Mac and the approved models: `recommended_fit`, `minimum_fit`, `already_installed`, `no_fit`, `unsupported`, or `unknown`. Unknown is never incompatible. |
| Approved catalogue | The Ollama artifacts Molly may install, with their digests, licences, origin evidence, and the pinned Ollama version. It ships with Molly and is checked against its SHA-256. |
| Readiness check | The bounded inference and the small Molly task that `molly:install-model` runs before it calls a model ready. |

## Bloom and GitHub

| Term | Meaning |
| --- | --- |
| Bloom | An optional macOS workspace and review tool. It owns the checkout and pull request screens; Molly owns the task and its evidence. |
| Bloom contract | `.molly/bloom-contract.json`, the versioned task description Bloom binds to a workspace. |
| Handoff | An envelope that passes a task to a child Bloom workspace with the same scope, after a person confirms it with `molly:handoff --approve`. Saved in `.molly/handoffs/`. |
| Recorded pull request, recorded merge | A URL or SHA a person supplied with `--approve`. Molly does not open or merge pull requests. |
| Thread link | A saved note that an Amp thread relates to a task. Not proof of execution. |
| Orb | A registered local worker with its own UUID, runtime and model, repository, and approved worktree root. It runs one task at a time in that task's own Git worktree. Hosted Orbs on another machine are not shipped. See [Execution targets](../execution-targets.md#local-orbs). |

## Seam verification

| Term | Meaning |
| --- | --- |
| Instruction pack | The complete versioned manifest, prose, schema, plan, examples and template for one seam. Application files override the whole bundled pack. `src/Seams/InstructionPacks.php`. |
| Seam contract | Explicit target state, production scope, behavior cases, expected outcomes and a reviewed negative control. A class name alone is not a contract. `src/Actions/PreviewSeamTests.php`. |
| Seam revision | Immutable instruction, contract, baseline, generated-test and policy snapshot attached to a saved planning review. New expectations require a new revision. `src/Models/SeamRevision.php`. |
| Seam attempt | One durable execution of the next permitted step, stored as an existing Run with linked retries and immutable artifacts. `src/Actions/RequestSeamStep.php` and `src/Actions/RecordSeamAttempt.php`. |
| Meaningful RED | Protected cases fail by assertion, and an executable baseline probe confirms their declared pre-implementation response. Bootstrap failure is not RED. `src/Actions/VerifySeamBehavior.php`. |
| Already-implemented path | Explicit intake verification that records GREEN without inventing historical RED. It still requires protected tests and sensitivity checks. `src/Actions/VerifySeamBehavior.php`. |
| Targeted negative control | One reviewed literal production change in an isolated copy. The named protected case must detect it and cleanup must succeed. `src/Actions/DetectFalseGreen.php`. |
| Seam handoff acknowledgement | A receiving agent names the exact revision, candidate and evidence digests after verification. This is distinct from the human-approved transfer to a child Bloom workspace. `src/Actions/AcknowledgeSeamHandoff.php`. |

## Measured review evidence

| Term | Meaning |
| --- | --- |
| Structure evidence | Deterministic file length, PHP function length, nesting and duplicate-block measurements for the authorized before and after snapshots. A threshold crossing is evidence for Tarpit check F, not a verdict. `src/Complexity/Structure/StructureEvidence.php`. |
| Review observation | A measured threshold crossing with a stable ID. The Tarpit reviewer cites IDs from the supplied snapshot, and Molly rejects unknown or stale citations. `src/Complexity/Structure/ReviewObservations.php`. |
