# Lifecycle of a parity change

Source: claude.ai artifact cac53b61-2751-4280-b12d-54ae1e110c39 (web page, version 1797879251-0184), converted from HTML. The page renders a swimlane diagram and tables from a script array `S` (16 stages); that data is expanded below.

A proposal for one unit of work, using a supernative parity ticket as the example. Merry reads, decides and watches, and hands each change to Molly as a hand-off file. Molly routes it to Haiku, Sonnet or Opus, writes and verifies. Molly can run on Claude alone, with no Ollama. A person locks the test, approves the files and posts. Code is generated only after a test on the native build fails, and most changes should leave at stage 4 with no code at all. Classify, Route and Verify use no model, so a pass does not depend on which model wrote the code. Tarpit is a model review, run once before generation as a baseline and once after on the delta.

Key: Decision point (yellow-edged card) · Exists today · Partly exists · To build · Built, not fully working (dashed card).

Proposal, not current behavior. Built on Merry `c7bf46f9` and Molly `703ad8e`. Scroll sideways to follow the lanes.

## The lanes

Three lanes (rows), 16 stage columns, work moves left to right; yellow-edged notes loop back.

- **Merry** (reads, decides, watches): stages 1, 2, 3, 4, 6, 13, 15, 16
- **Molly** (routes, writes, verifies, critiques): stages 8, 9, 10, 11, 12
- **A person** (locks, approves, posts): stages 5, 7, 14

Each lane card, in stage order (number, title, card text, status badge, decision flag, exit notes):

1. **Arrive** (Merry) — A web MR merges to main and Arrival picks it up. Status: Built, not fully working.
2. **Ingest** (Merry) — Retain source, build the code graph at that commit. Status: Exists.
3. **Analyze** (Merry) — Split the change into parts and map each to screens and routes. Status: Partly exists.
4. **Classify** (Merry) — One verdict per part, no model. DECISION. Status: To build. Exit: Ported, web only or sync carries → stop, record the reason (sync items go on the sync checklist).
5. **Confirm mapping** (A person) — Only when the native counterpart is unclear. DECISION. Status: Partly exists.
6. **Prove the gap** (Merry) — Terrarium test from the web change, run on the v4 build. DECISION. Status: Partly exists. Exit: Test passes on v4 → stop, drop the stage, no code.
7. **Lock the test** (A person) — Approve the failing test as the contract. Status: Exists in Molly.
8. **Tarpit baseline** (Molly) — Review the target native files before any code is written. DECISION. Status: Partly exists. Exit: Accidental complexity in a target file → ask the person: simplify first, or port as-is.
9. **Route** (Molly) — Adapter reads the Merry hand-off and picks Haiku, Sonnet or Opus. DECISION. Status: To build. Exit: No rule matches, or the hand-off is missing a field → Needs-you ask, no model call.
10. **Generate** (Molly) — The routed Claude model, or a local model, writes the native files only. Status: Exists for Ollama only, one file.
11. **Verify** (Molly) — Independent verifier, no model, sandboxed. DECISION. Status: Exists. Exit: FAIL → back to 10 (repair, then retry budget).
12. **Critique** (Molly) — Tarpit on the delta only, Clever and the gate receipt. DECISION. Status: Exists in PHP, not in Rust. Exit: New accidental complexity → simplification task back to 10.
13. **After evidence** (Merry) — Check the area on devices. Status: Partly exists. Exit: A check fails → back to 10.
14. **Approve and land** (A person) — Approve the exact files, open the MR, post. DECISION. Status: Exists.
15. **Watch** (Merry) — Seven days after merge or release. Status: Built, not fully working.
16. **Carry over** (Merry) — Each miss becomes new work. Status: Built, not fully working. Exit: New work → back to 4.

## Each stage

| # | Stage | Owner | What happens | Evidence that moves it on | Today |
| --- | --- | --- | --- | --- | --- |
| 1 | Arrive | Merry | Arrival reads Committed for new commits and merged MRs on main and records a LoopArrival for each one. | A LoopArrival row for the merge commit | Built, not fully working |
| 2 | Ingest | Merry | GraphCommit queues a code-graph ingest. Source is retained by repository, revision and path, with no AI. | A verified graph for the commit | Exists |
| 3 | Analyze | Merry | laravel-change-breakdown splits the MR into change objects. Anticipate maps the changed files to views, routes, screens, emitters and the behaviors that cover them, and checks each file on the native tip. | Change objects with their impact map | Partly exists |
| 4 | Classify | Merry | Each change object gets one verdict from facts: already ported, web only, sync carries it, diverged, or missing. Uses committed_reconciliations, mobilePresence and the native screen registry. *Ported, web only or sync carries → stop, record the reason (sync items go on the sync checklist)* | A verdict and its citations for every part | To build |
| 5 | Confirm mapping | A person, with a model | For renamed files or dynamic view names, Sonnet proposes the native counterpart and a person confirms it. Today this is the Detect stage, which can mark itself met. | A confirmed mapping, recorded with who confirmed it | Partly exists |
| 6 | Prove the gap | Merry and Terrarium | Write the test from the web MR (change-to-terrarium-test), seed a persona, run it on the v4 build with before shots. Same rule as ReproProof: only a failed run with before shots counts. *Test passes on v4 → stop, drop the stage, no code* | A failed Terrarium run with before shots | Partly exists |
| 7 | Lock the test | A person | molly:lock-test --approve freezes the test and records the RED baseline. The test can no longer be edited by the generation run. Merry then writes handoff.json for the change object. | A locked test digest, RED baseline and handoff.json | Exists in Molly |
| 8 | Tarpit baseline | Molly | Clever probes measure the target files in code first. Tarpit's seven questions (A to G) are then asked of the model about the files as they are now, cached by file hash. Findings become constraints in the generation prompt and facts in the hand-off. Today Tarpit runs only inside the run, before and after together; a standalone pre-pass is new. *Accidental complexity in a target file → ask the person: simplify first, or port as-is* | A baseline review and Clever numbers per target file | Partly exists |
| 9 | Route | Molly adapter | Reads handoff.json for the change object (verdict, kind, mapped native files, who confirmed the mapping, locked test, sensitive areas, size) and matches rules, not a model, to pick a tier. Writes route.json with the model, the rules that matched and the reason. A person can pin a tier per task. *No rule matches, or the hand-off is missing a field → Needs-you ask, no model call* | route.json in the journal | To build |
| 10 | Generate | Molly Rust | The model named in route.json runs through a provider adapter: Claude Code (subscription) or the Anthropic API (metered), or Ollama when configured. A task.json pinned to the supernative commit, with the mapped native files as authorized files and the locked test as protected. The model proposes; it never decides. Multi-file edits are still to build (MME-9364). | A candidate diff in the journal | Exists for Ollama only, one file |
| 11 | Verify | Molly Rust | molly-verify checks scope and protected files and confirms each required test passed, by file or class. Other commands only reach REVIEW_REQUIRED. *FAIL → back to 10 (repair, then retry budget)* | verdict.json PASS | Exists |
| 12 | Critique | Molly, Merry gate | Tarpit asks the model the seven questions again and compares with the stage 8 baseline, so only complexity the change added can block. Clever before-and-after numbers are measured in code. Merry's gate receipt covers the screens the change reaches. The reviewing model is a different call from the one that wrote the code. *New accidental complexity → simplification task back to 10* | No new accidental complexity; gate PASS or REVIEW REQUIRED with reasons | Exists in PHP, not in Rust |
| 13 | After evidence | Merry and Terrarium | Native checks: the test, neighbouring screens, accessibility, stress and slow network on supernative, with after shots per device and persona (CheckCells). *A check fails → back to 10* | Passing runs with after shots | Partly exists |
| 14 | Approve and land | A person | molly:approve --approve on the file digest. Merry drafts the write-up and MR description. The person opens the MR and posts on Linear; nothing posts for them. | Approval digest, MR URL, merge SHA | Exists |
| 15 | Watch | Merry | Suites at the merged tip, persona reseed, every touched screen shot as new baselines, core-smoke screentests, Sentry on the release, one upgrade attempt. | Watch record with every miss named | Built, not fully working |
| 16 | Carry over | Merry | Every Watch miss becomes a Needs-you ask or a proposed behavior; superseded baselines are marked. *New work → back to 4* | No unowned misses | Built, not fully working |

## Loops back

| From | To | When | Limit |
| --- | --- | --- | --- |
| 8 Tarpit baseline | A person | A target file already carries accidental complexity that the port would build on | The person chooses: simplify first as its own task, or port as-is with the finding recorded |
| 11 Verify | 10 Generate | molly-verify says FAIL | One repair per run; 3 attempts per task; 3 per failure fingerprint; then a Needs-you ask |
| 11 Verify | 9 Route | FAIL twice, or the same failure fingerprint again | Escalate one tier: Haiku to Sonnet, Sonnet to Opus. A failure on Opus becomes a Needs-you ask |
| 12 Critique | 10 Generate | The change adds accidental complexity that the baseline did not have | A simplification is a new task against the same locked test, routed again |
| 13 After evidence | 10 Generate | Neighbouring screen, slow network or accessibility check fails | Counts against the stage's 3 rounds |
| 14 Approve | 10 Generate | The person rejects the change, or files change after approval | A new approval is needed |
| 16 Carry over | 4 Classify | A Watch miss becomes a new behavior or task | Watch window, 7 days |

## Routing a hand-off

The adapter at stage 9 reads facts Merry already recorded and picks the cheapest tier that fits. Rules are checked top down, Opus first, and the first match wins.

| Tier | Pick it when the hand-off shows | Typical parity work | Also used for |
| --- | --- | --- | --- |
| **Opus** `claude-opus-5-5` | Verdict is *diverged*; or a person had to confirm the mapping at stage 5; or a sensitive area is touched (auth, payments, sync, migrations, app state); or more than 5 native files; or the Tarpit baseline found accidental complexity in a target file; or escalated from Sonnet | Native already does it differently and the web behavior has to be merged into that design | Repair after a repeated failure fingerprint |
| **Sonnet** `claude-sonnet-5-5` | Verdict is *missing*, mapping confirmed by rule, 2 to 5 native files, a locked test exists; or escalated from Haiku. This is the default | Port a view with its controller or Livewire component, a new route with validation | Proposing the native counterpart at stage 5 |
| **Haiku** `claude-haiku-5-5` | Verdict is *missing*, one native file mapped 1:1, change kind is copy, config, translation or a validation rule, small web diff, no sensitive area, clean Tarpit baseline | Copy change, a new config value, a label or a rule ported as-is | Drafting the write-up and MR description at stage 14; summarizing a failure for the Needs-you ask |

Escalation: one FAIL on Haiku moves to Sonnet; two FAILs on Sonnet, or the same failure fingerprint twice, move to Opus; a FAIL on Opus becomes a Needs-you ask. The total budget stays 3 attempts per task. Each attempt records its tier, so Clever can report what each tier costs and how often it passes.

## Molly with Claude only

| Piece | Today at `703ad8e` | Change |
| --- | --- | --- |
| Agent setting | `runtime.agent` defaults to `ollama`; `ConfigureAgent` accepts only `amp` and `ollama` | Accept `claude`, with a transport of `claude-code` (subscription) or `anthropic-api` (metered). Setup stops asking for an Ollama model |
| Rust loop | `molly-core run` talks only to Ollama (`--ollama <url>`) | A provider trait with Ollama and Claude adapters; the model id comes from `route.json` |
| Provider ranking | `RoutingAdvisor` ranks providers local first, then subscription, then metered when `usage.allow_metered` is on | Keep it for choosing the provider. Tier choice is a separate step that runs after it, inside the chosen provider |
| Usage | `ClaudeCodeUsageCollector` reads 5-hour and 7-day token totals; `anthropic-api` is detected by its env var and off until metered spend is allowed | Route down a tier, or wait, when the Claude Code block is close to its limit; record the tier on every attempt |
| Hand-off | None; Merry and Molly share no code | `handoff.json` per change object, written by Merry at stage 7, read only by the adapter |

Sources: Merry `App\Support\TrackStages` (web-port stages), `app/Loop/Anticipate` (`mobilePresence`, `parityItems`), `App\Support\ReproProof`, `app/Loop/Watch`; Molly `docs/operating/molly-first.md`, `docs/verification.md`, `docs/tasks.md`, `src/Usage/RoutingAdvisor.php`, `src/Usage/CredentialedProviders.php`, `src/Usage/ClaudeCodeUsageCollector.php`, `src/Actions/ConfigureAgent.php`, `crates/molly-core/src/main.rs`.

## Note on "Tarpit checks A to G"

The page says only "Tarpit's seven questions (A to G)" at stage 8 and again at stage 12. It does not name or define checks A through G individually anywhere in the page.
