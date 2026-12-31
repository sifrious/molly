# Editable seam instructions

Molly can generate and verify tests for stateless JSON controllers and non-interactive Artisan commands. Both use the same saved planning review, protected-test lock, completion policy and receipt store. A coordinating model can choose cases and propose implementation changes. Only application actions record verification results.

The initial executable packs cover `laravel-framework/controllers` and `laravel-framework/commands` on Laravel 12 or 13. The Event Listeners seam (`laravel-framework/event-listeners`) dispatches through actual app registration, tests ShouldQueue routing/serialization and duplicate delivery independently, and never uses Event::fake() for the listener under test. `resources/seams/catalogue.json` retains all 155 source guides and their 465 implementation issues, including their fixture and failure guidance. The other 153 adapters are pending. A catalogue entry does not mean that its generator or platform checks have run. The [coverage matrix](#coverage-matrix) extends each entry to Rust, Go and Java without claiming an equivalent.

## Publish and inspect

Run these commands in the consuming application after installing Molly and running its migrations:

```bash
php artisan vendor:publish --tag=molly-seams
php artisan vendor:publish --tag=molly-seam-config
php artisan molly:seam list --json
php artisan molly:seam inspect --seam=laravel-framework/controllers --json
```

Each complete pack lives in `resources/molly/seams/<package>/<seam>/`. It contains `manifest.json`, `instructions.md`, `input.schema.json`, `plan.json`, `examples/good.pest.stub`, `examples/bad.pest.stub` and `templates/feature.pest.stub`. `publication.json` records the original published contents for upgrade comparisons. Commit these files with the application.

A complete application directory overrides the bundled pack. When no application directory exists, Molly uses the complete bundled pack. An incomplete directory, linked file, unsupported schema or incompatible package version stops execution. Molly never borrows individual files from another version. Inspection returns exact contents, source paths, versions, hashes and local changes.

Ordinary publishing preserves existing files. An explicit `vendor:publish --force` overwrites local edits. Molly does not invoke it. After a package upgrade, run:

```bash
php artisan molly:seam compare --seam=laravel-framework/controllers --json
```

The result includes original, local and new package contents for each file. It flags conflicting edits and missing publication history. Comparison does not write files and remains available for malformed local manifests. Resolve each conflict in the application pack, update its publication baseline deliberately, and create a new revision. Do not replace the original baseline before reviewing the comparison.

## Contracts and generation

The input contract names the target, whether it exists or is planned, the protected test path, approved production files, explicit cases and one reviewed negative control. Every case includes the expected result and its baseline response. The HTTP adapter asserts the exact JSON object and status through Laravel's HTTP kernel. The console adapter invokes the registered command through Artisan and checks output and exit status.

These adapters currently accept empty `accepted_state` and `fixtures` only. They do not set up authentication, database rows, interactive prompts or external services. Use a dedicated adapter for those requirements; do not describe setup in prose and assume it happened. Each generated case must fail on the declared baseline, or the contract must explicitly select `verification_path: already_implemented`. That alternative records intake GREEN and `historical_red: false`.

Inputs are JSON Schema 2020-12. External schema references are refused. Local schemas may tighten the adapter contract but cannot remove its required outcomes. Templates accept a PHP opening tag, comments and one `{{cases}}` placeholder. Registered PHP code renders the assertions, so a template edit cannot replace them with `expect(true)`.

## A controller example

Save this contract outside the tracked application files, or commit it before creating the revision. The example assumes `/ready` returns 404 before implementation and that no other production changes are pending. It is the `contract` of the bundled `conformance.json`, which Molly's own tests run; see [Seam conformance across languages](seam-conformance.md).

```json
{
  "schema_version": 1,
  "name": "Readiness",
  "symbol": "App\\Http\\Controllers\\ReadyController",
  "path": "app/Http/Controllers/ReadyController.php",
  "target_state": "planned",
  "test_path": "tests/Feature/ReadinessTest.php",
  "production_paths": ["app/Http/Controllers/ReadyController.php", "routes/web.php"],
  "accepted_state": {},
  "fixtures": [],
  "cases": [{
    "id": "ready",
    "description": "reports readiness",
    "method": "GET",
    "uri": "/ready",
    "input": {},
    "expected": {"status": 200, "json": {"ready": true}},
    "before": {"status": 404}
  }],
  "negative_control": {
    "path": "app/Http/Controllers/ReadyController.php",
    "find": "'ready' => true",
    "replace": "'ready' => false",
    "case_id": "ready"
  }
}
```

Complete `molly:plan 'Add the readiness endpoint'`, then use its plan ID below. Read the returned preview and use its exact revision ID and digest. The capitalized values are placeholders for those returned fields.

```bash
php artisan molly:seam validate --seam=laravel-framework/controllers --contract=/tmp/ready.json --json
php artisan molly:seam plan --plan=PLAN_ID --seam=laravel-framework/controllers --contract=/tmp/ready.json --json
php artisan molly:seam preview --revision=REVISION_ID --json
php artisan molly:seam write --revision=REVISION_ID --digest=DIGEST --json
php artisan molly:seam advance --revision=REVISION_ID --digest=DIGEST --step=harness --key=harness-1 --wait --json
php artisan molly:seam advance --revision=REVISION_ID --digest=DIGEST --step=pre --key=pre-1 --wait --json
```

Continue only when each step returns `PASS`. PRE runs the protected test and requires assertion failures for every new case. A separate temporary test checks the declared baseline response. Syntax errors, missing dependencies, an unrelated 403 or a broken bootstrap cannot establish the expected 404-to-200 change. Molly removes the temporary test afterward.

A person reviews the generated test and authorizes its existing protected-test lock:

```bash
php artisan molly:lock-test TASK_ID --approve
php artisan molly:seam advance --revision=REVISION_ID --digest=DIGEST --step=lock --key=lock-1 --wait --json
```

Implement `ReadyController::__invoke()` to return `response()->json(['ready' => true])`, and register `Route::get('/ready', ReadyController::class)` in `routes/web.php`. Keep the protected test unchanged. Molly's model task execution also refuses implementation before the seam lock step passes.

```bash
php artisan molly:seam advance --revision=REVISION_ID --digest=DIGEST --step=implementation --key=implementation-1 --wait --json
php artisan molly:seam advance --revision=REVISION_ID --digest=DIGEST --step=post --key=post-1 --wait --json
php artisan molly:seam advance --revision=REVISION_ID --digest=DIGEST --step=sensitivity --key=sensitivity-1 --wait --json
php artisan molly:seam advance --revision=REVISION_ID --digest=DIGEST --step=cleanup --key=cleanup-1 --wait --json
php artisan molly:seam report --revision=REVISION_ID --json
```

POST requires every protected case to pass. Sensitivity copies the candidate into a private temporary directory, proves the unchanged copy passes, applies the exact reviewed replacement once, and requires the named case to fail by assertion. It removes the copy and records cleanup. It never mutates the working candidate. This proves sensitivity to that replacement; it is not a comprehensive mutation score or a tarpit review.

The receiving agent checks the report's artifact hashes and acknowledges its exact identities:

```bash
php artisan molly:seam acknowledge --revision=REVISION_ID --digest=DIGEST --candidate-digest=CANDIDATE_DIGEST --evidence-digest=EVIDENCE_DIGEST --recipient=receiving-verifier --json
php artisan molly:seam advance --revision=REVISION_ID --digest=DIGEST --step=handoff --key=handoff-1 --wait --json
php artisan molly:seam report --revision=REVISION_ID --json
```

Only the final report with `completed: true` establishes completion of this seam plan. A queued run, recommendation, acknowledgement or skipped check does not establish completion. The seam receipt covers the selected behavior cases. Molly's separate seven-check tarpit review and Clever measurements retain their own results and limitations.

## MCP and reconnecting

Start the existing local server with `php artisan mcp:start molly`. A compatible host must support stdio MCP tools with structured results, resources and prompts, and persist the revision ID, digest and request key between requests. Model tool support comes from the host. No provider SDK or provider credential is required by the seam actions.

The read-only `molly_seam_read` tool exposes `list`, `inspect`, `compare`, `validate`, `preview`, `status`, `report`, `graph` and `coverage`. It refuses mutations server-side. Hosts can allow it independently of the mutating tool.

The `molly_seam` tool accepts these `operation` values:

| Operation | Result |
| --- | --- |
| `list`, `inspect`, `compare` | Packs, provenance and upgrade comparison |
| `validate`, `plan`, `preview` | Validated cases, frozen revision and proposed test |
| `write` | Authorized deterministic test and existing Molly task |
| `advance` | Durable attempt ID for the next permitted step |
| `status`, `report` | Results, artifact references, blockers and allowed next actions |
| `cancel`, `resume` | Cancellation request or recovery of the active attempt |
| `acknowledge` | Receipt of the exact handoff identities |
| `graph`, `coverage` | Read-only seam graph and cross-language coverage matrix |

Fields use underscores in MCP and hyphenated CLI options. CLI `--contract` reads a JSON file; MCP `contract` is the JSON object. The resource templates are `molly://seams/{package}/{seam}` and `molly://seam-runs/{revision}`. The `seam-instructions-prompt` prompt takes `revision` and reads its frozen instructions and contract.

MCP advance always queues. Use a persistent queue connection with `retry_after` greater than the worker's 3600-second job timeout and run the existing worker. CLI `--wait` performs one bounded step locally. All paths preserve Molly's sandbox refusal. An unavailable sandbox or platform remains a blocker; this workflow does not change isolation configuration.

After reconnecting, read `status`. Repeat an uncertain request with the same key to retrieve its saved attempt. A failed check requires a new key for a linked retry. Each revision permits at most `molly-seams.max_step_attempts` distinct saved requests per step (default 3, range 1–10), including failed, stopped and interrupted requests. Repeating the same key or resuming an existing run never spends another slot, even at the limit. At exhaustion, `SEAM_ATTEMPT_LIMIT_REACHED` blocks new requests for that step; review the evidence before an operator explicitly changes the live limit or starts a new reviewed plan. No verification request spends `molly.max_attempts` or `molly.repair.per_failure`, including the step called `implementation`, which checks scope rather than editing code. `resume` requeues an active attempt. If a worker stopped while running, recovery records `NOT_RUN` and requires a new attempt; it never silently reruns the interrupted test. When a worker dies after it saved a result, nothing has to be repaired: Molly works out the next step, the status and the results of a plan from its saved attempts each time. An attempt that ended without a result, for example because its task was stopped, is not active any more, so the step can be requested with a new key.

Cancellation preserves generated tests and evidence. A running bounded check finishes or times out, cleans up, and cannot advance the cancelled revision. This is cooperative cancellation, not a promise of immediate process termination. Cancelling a completed or superseded revision changes nothing. When the cancellation arrives while the last step finishes, the revision is `cancelled`, and its passed steps stay readable.

## Seam guidance in Ask

`molly-core ask` and the read-only `molly-mcp` engineering tools answer seam questions from the same packs. A request with a `seams` object returns `seam_guidance`: each applicable pack with its digest, `application` or `package` origin, Composer compatibility and executable status, the pack's own cases and negative control as suggested verification, the native Laravel idiom cited from installed-version docs, and advisory Tarpit and Clever evidence from the cited spans. A broken or incompatible application pack is reported as `pack_unavailable` and never replaced by the bundled pack. A requested handoff is a draft: it writes nothing, creates no revision and approves nothing. See [Seam guidance](amp-engineering-skill.md#seam-guidance).

## Seam graph

`graph` projects the catalogue, the installed packs and, optionally, one saved revision into a single read-only graph. It writes nothing, holds no lock and makes no model call. The CLI and the `molly_seam_read` MCP tool return the same JSON.

```bash
php artisan molly:seam graph --json
php artisan molly:seam graph --revision=REVISION_ID --json
```

Without a revision, the graph has one `seam` node per catalogue entry, one `pack` node per installed pack with its `step` nodes and `prerequisite` edges, and the locked `package` each pack requires. A seam is `executable` only when `molly:seam plan` would accept its pack: the pack loads, its package version is supported, its plan steps validate, its test template passes the preview rules, and its test adapter is registered. Otherwise the seam is `pack_unavailable` or `adapter_unregistered`, with the pack ID and the error code in `pack` and `reason`, or `catalogue_only` when no pack exists. When several packs name one seam, each gets an `implements` edge and an executable one decides the seam. The catalogue's own `availability` text is kept under `declared` and never decides the result; `coverage.catalogue.disagreements` lists every entry where the two differ, and `duplicate_ids` lists repeated catalogue IDs, which are counted once. When `composer.lock` is missing or is not valid JSON, every pack is `pack_unavailable` and the catalogue still projects. The catalogue source digest hashes the decoded catalogue, so reformatting the file does not change it.

With `--revision`, the graph adds the revision, its protected test and production files, the target symbol, each behavior case with its `position` in the contract, the reviewed negative control, one `plan_step` node per frozen step, the newest 200 attempts and the newest 500 Tarpit findings saved on those attempts. The revision node names its `next_step`, and each attempt carries `sequence`, its position among the projected attempts with the oldest at 0. A revision whose verified snapshot names another workspace is refused with `WORKSPACE_MISMATCH`. A revision whose saved snapshot no longer matches its digest is shown with `snapshot: rejected` and `freshness.reason: SNAPSHOT_DIGEST_MISMATCH`. Molly reads nothing else from that snapshot, its workspace included: the graph shows the revision's IDs, number and digest and its attempts, leaves `status`, `completed`, `blockers`, `allowed_actions` and `next_step` null, and marks the other revision relations `not_projected`.

`freshness.status` is `current` when the snapshot digest, the frozen pack, the planning answers, the written test (once a task exists), the approved file scope and every PASS result's artifacts still match. Otherwise it is `stale`, and `freshness.reason` names the first failed check, such as `STALE_EVIDENCE` or `ARTIFACT_DIGEST_MISMATCH`. Each recorded step also checks its own artifacts: `artifacts_verified` is false when any is missing or changed, and `current` is true only when the revision is current and that step's artifacts verify. A step without a saved result is `NOT_RUN` with `recorded: false`. An artifact path that is missing, changed, or a symlink counts as unverified. File nodes show the baseline and current SHA-256; the protected test's current hash is read from disk, and before the test is written its `changed_since_baseline` is null. The target symbol's `resolution` is `resolved`, `unresolved`, `ambiguous`, `unterminated`, `missing` (a planned target not created yet) or `unreadable`.

A Tarpit check the reviewer did not return is `not_recorded`, and an unknown status is `invalid`; neither reads as clean. A finding is linked to a file with `found_in` only when it names a file in the revision, a positive line and a code from A to G. Other findings stay in the graph with `reference: rejected` and a reason; on a rejected snapshot that reason is `revision_files_unknown`, because the graph cannot say which files the revision has. Molly does not keep the file contents the reviewer saw, so `line_verified` is always false.

Every node's `metadata.evidence` says what established it:

| Value | Meaning |
| --- | --- |
| `declared` | Written in the catalogue, a manifest, a plan or the contract. A plan step without a saved result and a symbol without a resolved span carry this. |
| `observed` | Read from installed packs, `composer.lock`, workspace file hashes or saved revision and attempt records. |
| `syntax` | Found in PHP tokens. The target symbol's line span uses rule `php-token-declaration-span@1`, which does not load the file and matches names case-insensitively. Runtime declarations such as `class_alias()` stay `unresolved`. |
| `runtime` | A recorded step result whose saved artifacts verified during this projection. |
| `model` | Returned by the Tarpit reviewer model, including its check statuses. It is not mechanically verified. |

No heuristic analyzer feeds the graph yet. `coverage.relations` marks each relation `computed`, `not_requested` (revision relations without `--revision`), `not_projected` (revision relations of a rejected snapshot) or `unsupported`. `calls`, `side_effects` and `dataflow` are `unsupported`: no analyzer produces them, so their absence says nothing about the code.

To open the Tuitor lesson for a finding, pass its key to `molly:lesson`; see [Lessons from a finding](lessons.md#lessons-from-a-finding).

`digest` is the SHA-256 of the rest of the result, so any visible change changes it. Molly does not cache the graph. The projection reads the newest 200 attempts, counts the task's runs to report `attempts_truncated`, keeps the newest 500 findings, and has no cancellation of its own. Listing workspace files through `git ls-files` stops after 30 seconds; hashing those files and the saved artifacts has no time limit.

## Coverage matrix

`coverage` projects every catalogue row into one cell per language: PHP, Rust, Go and Java. The 155 rows produce 620 cells. It reads `resources/seams/catalogue.json`, `resources/seams/coverage.json` and the bundled pack manifests, writes nothing and makes no model call. The command exits 1 when any check fails.

```bash
php artisan molly:seam coverage
php artisan molly:seam coverage --json
php artisan molly:seam coverage --json --seam=MME-6433
php artisan molly:seam coverage --json --family=routing-validation-auth
```

By default the result holds `status`, `catalogue`, `checks`, `counts`, `families` and `queues`, about 28 KB of JSON for the bundled catalogue. `--seam` takes a catalogue ID and `--family` a family ID; either adds `filter`, the matching catalogue rows under `seams`, and their cells under `cells`. Both together return the rows that match both; when none does, the lists are empty and the summary says so. The `molly_seam_read` MCP tool takes the same `seam` and `family` arguments and returns the same JSON as `--json` for the same arguments. `digest` covers the whole projection, so every view of one catalogue and coverage file has the same digest.

The catalogue stays the only list of seams. `coverage.json` stores only what a person or a cited source decided:

| Key | What it records |
| --- | --- |
| `catalogue` | The catalogue's `sha256` (the seam graph's catalogue source digest) and Git `blob` hash the file was reviewed against, and the `commit` it was read from. Molly checks `sha256` and `blob`. It cannot check `commit` offline, so the result labels it `commit_checked: false`. |
| `default_owner` | The issue that owns every Rust, Go and Java cell nobody has adjudicated: MME-9411, which expands variants family by family. |
| `families` | The seven behavior family IDs and their names. |
| `platforms` | The target platforms of each catalogue package. Every row of a package shares them. |
| `seams` | For each catalogue ID: its families, primary first, and `row_sha256`, the digest of the catalogue fields the families were decided against. |
| `cells` | Explicit adjudications for one seam and language, each with an owner issue, the issue it was decided in, and the row digest it was recorded against. |

`row_sha256` and `recorded_against` hash only `source_guide_id`, `name`, `labels`, `upstream_test` and `fixtures_and_cases`, with keys sorted at every depth. `fixtures_and_cases` is included because the family assignments and the `MME-6540/php` adjudication were read from it. Recording a result changes `verification_state` and `availability`, which no decision depends on, so it does not mark a decision stale. The whole-catalogue `sha256` still changes.

Everything else is derived. A PHP cell is `native` when the catalogue pins a PHP upstream test for the row. Its owner is the row's parent issue, and its implementation and verification states are the row's `availability` and `verification_state`. When a bundled pack implements the row, `variant.pack` names it and `variant.version` is the pack's package constraint, such as `^12.0 || ^13.0`. Otherwise `variant.version` is the commit the upstream test is pinned to. The upstream test stays the reference either way. When the pinned test is not a PHP file, as for Mix and Sail, the PHP cell is `unknown`. A Rust, Go or Java cell without an adjudication is `unknown`, owned by `default_owner`, with the evidence gap `No upstream Rust reference is recorded.` Molly does not infer an equivalent from the PHP behavior or from a name.

Only the catalogue's prose can say a pinned PHP test is not executable, so that case is a stored adjudication. `MME-6540/php` (SuperNative Accessibility) is `unknown` and quotes the catalogue's evidence gap: the pinned `AccessibilityTest.php` holds imports, comments and a helper, with no executable test.

| Cell field | Meaning |
| --- | --- |
| `families` | Behavior family IDs, primary first. A seam can belong to several families, and a family holds many seams. |
| `disposition` | `native`, `composed`, `partial`, `no_equivalent`, `not_applicable` or `unknown`. |
| `mapping` | `mapped` once a disposition other than `unknown` is recorded, `candidate` when an adjudication names a variant without deciding the disposition, otherwise `unmapped`. |
| `implementation` | For PHP, the catalogue's `executable` or `pending_adapter`. Other languages are `not_implemented` until an adapter exists. |
| `verification` | For PHP, the catalogue's `verification_state`. Other languages are `NOT_RUN`. |
| `evidence` | The [conformance records](seam-conformance.md) a bundled pack ships for this row and language, each with its status, revision, command, exit code, artifact digest, limitation and `stale` flag. Empty for every other cell. A record never changes `disposition` or `verification`. |
| `owner` | The Linear issue that owns the cell. Molly never names a person. |
| `rationale` | Why the cell has its disposition. |
| `variant` | Language, framework, runtime, version, platforms and bundled pack, kept as separate fields, or null when no variant is named. |
| `native_capability` | The construct in that framework that carries the behavior, or null. |
| `upstream_reference`, `evidence_gap` | The cited source, and what is still missing. |
| `recorded_against`, `stale` | The row digest the decision was made against, and whether those fields have changed since. |
| `next_action`, `tracked_by` | The next step and the issue that already tracks it. |

Every cell has a version, an upstream reference and a native capability, or an `evidence_gap` that says what is missing. An adjudication that claims `native`, `composed` or `partial` must also cite an `upstream_reference` and name a variant. The first adjudications record the candidate reference adapters MME-9408 and MME-9410 name for controllers and commands: Axum, net/http, Spring MVC and Clap. Their disposition stays `unknown` until a shared case runs against them. The shared cases and each variant's recorded result live in the packs' conformance files; [Seam conformance across languages](seam-conformance.md) describes them, and no Rust, Go or Java record has run. `molly:seam graph` still decides whether a PHP pack can execute in a given application; the matrix repeats what the catalogue declares.

The families are:

| ID | Name |
| --- | --- |
| `routing-validation-auth` | Routing, validation and auth |
| `di-domain-actions` | Dependency injection and domain actions |
| `persistence-transactions` | Persistence and transactions |
| `async-queues-workflows` | Asynchronous work, queues and workflows |
| `io-cache-config` | I/O, cache and configuration |
| `ui-native-admin` | UI, native and admin |
| `tooling-operations-providers` | Developer tooling, operations and providers |

`families` in the result lists each family's seams, how many seams it is primary for, and the IDs of the variants its cells use, so one Laravel release maps to every family it serves.

### Coverage checks

Each check reports `pass` or `fail` with findings that name the ID, the reason, and the expected and observed values. `status` is `pass` only when all five pass. The checks also cover conformance records; [How Molly checks the records](seam-conformance.md#how-molly-checks-the-records) lists their reasons.

| Check | Fails when |
| --- | --- |
| `omissions` | A catalogue row has no seam adjudication, a catalogue package has no platform entry, or an adjudication lists no family or platform. |
| `duplicate_ids` | A catalogue ID, seam, cell, family or package entry repeats, or a family or platform list repeats a value. |
| `drift` | A seam, cell, platform entry or bundled pack names a catalogue ID or package that no longer exists; a bundled pack names a row of another package (`pack_package_mismatch`); a family has no seam; or the catalogue's `sha256` or Git `blob` differs from the frozen value. A renamed ID shows as the old ID here and the new ID under `omissions`. |
| `unsupported_values` | A catalogue row lacks a field the projection reads, or its `availability` or `verification_state` is outside the supported values. A platform, language, disposition or family is unsupported; `any` is listed with another platform; an owner or `decided_in` is not an issue ID; a stored cell lacks a field; a claim has no upstream reference or variant; or a cell has no evidence gap while its version, reference or native capability is missing. |
| `stale_evidence` | A seam or cell adjudication was recorded against row fields that have changed since. |

A refused value is never used. A refused catalogue row is not projected. A refused cell adjudication leaves its cell as a missing adjudication would, and a refused family or platform list leaves the seam or package with none. `tests/Feature/SeamCoverageTest.php` runs the checks against the bundled files, so a catalogue edit without a reviewed coverage update fails the suite.

The `blob` check hashes the exact bytes of `catalogue.json`, so reformatting the file fails it even when no value changed. `.gitattributes` marks the file `-text`, so a checkout with `core.autocrlf=true` keeps its LF line endings. After a reviewed catalogue change, refreeze every field of `catalogue`: `sha256` and `blob` to the `observed` values the drift findings print, and `commit` to the commit you reviewed. Then review each changed row's families and cells and set its `row_sha256` and `recorded_against` to the `observed` digest of its stale finding. The stale finding exists so that a catalogue edit cannot quietly carry old decisions.

### Work queues

`queues` groups every cell that still needs work by its primary family and language, so each open cell appears once, by ID. `actions` counts the queue's cells by next action: `review` for stale evidence, `adjudicate` for an `unknown` disposition, `implement` for a claimed variant without an executable adapter, and `verify` when the adapter exists and verification has not run. A cell is closed only when it is adjudicated as `no_equivalent` or `not_applicable` under an owner issue, or when it is claimed, executable and verified.

`issues` counts the queue's cells by the issue that already tracks them: the catalogue's generator, verification or parent issue for a derived PHP cell, and the cell's owner otherwise. `untracked` counts cells no issue covers; it appears only when `default_owner` is refused. Read a queue's cells with `--seam` or `--family` before creating any issue, and create at most one per queue rather than one per cell.

## Seam explorer

`molly:seam-explore` draws the seam graph for a person. It reads the graph `molly:seam graph` returns, turns it into one view, and draws every screen from that view, so `--json` and the screens always agree.

```bash
php artisan molly:seam-explore
php artisan molly:seam-explore --seam=MME-6433
php artisan molly:seam-explore --revision=REVISION_ID --section=steps
```

| Section | Shows |
| --- | --- |
| `overview` | Catalogue counts by capability, each seam that has a pack, seams without a pack by package, disagreements with the catalogue text, and which relations were computed. |
| `seam` | One catalogue entry with `--seam`: its guide, upstream test, tickets, declared and derived state, the pack that decided it with that pack's plan, and any other pack that names the seam. |
| `revision` | Freshness, snapshot state, verification path, the RED proof, the next step, allowed actions and open checks. |
| `contract` | The target symbol and its declaration span, each file's baseline and current hash, the behavior cases and the negative control. |
| `steps` | Every frozen step in order with its state, recorded result, artifact check, attempt count and prerequisites. |
| `review` | Each Tarpit review in recorded order: the seven checks and every finding with whether it links to a revision file. |

Each step shows one state, in words as well as a glyph:

| State | Meaning |
| --- | --- |
| `passed` | A recorded PASS whose artifacts verified while the revision is current. |
| `failed` | A recorded FAIL. |
| `stale` | A recorded PASS or REVIEW_REQUIRED whose artifacts changed, or that was recorded before the revision stopped being current. A FAIL stays `failed`. |
| `review_required` | A recorded REVIEW_REQUIRED, such as a lock that waits for a person to run `molly:lock-test --approve`. |
| `next` | The step the revision would run now, including one whose last attempt recorded NOT_RUN because it could not run. |
| `blocked` | The next step while the revision guard fails. |
| `not_run` | Any other step without a result, or with a recorded NOT_RUN. |

On `baseline_red`, PRE passes only when every case failed for missing behavior, so the revision screen reports RED as proven by PRE. When PRE's evidence is no longer current, it reports the proof as stale and names the freshness reason. On `already_implemented`, it says PRE did not prove RED and that `historical_red` is false. When the snapshot failed its digest check, completion, open checks, allowed actions and RED read as unknown, and every finding's link reads `revision files unknown`.

The graph keeps the newest 200 attempts and 500 findings. When it left any out, the revision, steps and review screens say so, because attempt counts and reviews then cover only what the graph kept.

The explorer is read-only. It names the allowed `molly:seam` actions but runs none of them. It draws no animation, so reduced-motion settings change nothing, and it has no cache to turn off. The screens use the Molly terminal components, which wrap at word boundaries and never split a word. `--width` above 96 draws at 96 columns. A word longer than its column, such as a URL, a file path or a rule name, stays whole so it can be copied, and that one line runs past the width. At 38 columns that happens to most paths.

## Frozen revisions and extensions

`src/Actions/CreateSeamPlan.php` freezes exact pack contents, template versions, behavior cases, baseline commit, working-tree hashes, environment identity, generated tests, capabilities and verification policies. Instructions, protected tests or expectations changing require a new revision. The revision with the highest number is the current one, and the earlier ones are `superseded` unless they were cancelled. Earlier revisions and attempts remain readable. Changes outside approved production files stop execution. Production changes after POST invalidate its evidence.

`plan.json` selects typed `Sifrious\Molly\Seams\StepHandler` implementations by name, with schema-validated arguments and dependencies on earlier steps. Register additional names in `molly-seams.handlers`; Laravel's container resolves their dependencies. The built-in step names and order cannot be replaced or omitted. Handlers receive the frozen revision, saved attempt and owned evidence directory, and return a `StepResult`. `$revision->progress()->results` holds the latest result of each earlier step, by step name. The revision has no columns `results`, `status`, `cursor` or `active_run_id`.

The attempt's `effective_config` holds the settings of the step, with a Pest limit of at most a third of `molly-seams.step_timeout`. A handler that runs Pest through `Sifrious\Molly\Actions\VerifyChanges` passes them on as the last argument:

```php
$settings = RunSettings::fromEffectiveConfig($attempt->effective_config);
$result = $this->verify->handle($workspace, $testPath, $evidenceDirectory, $settings);
```

Handler registration is trusted application PHP. Do not expose it as client input. Markdown and JSON cannot register PHP classes or arbitrary shell commands. Approval and required/advisory policies remain in the existing `molly.verification.seam_<step>` and `molly.verification_actions.seam_<step>` configuration, frozen when the revision is created. Pack edits do not change them.

Attempts append lifecycle events with actor, correlation and causation IDs. They record expected and observed results, command arguments, exit codes, duration and sanitized artifacts under `.molly/receipts/<run-id>/`. Retries link to earlier attempts. Missing or modified artifacts block further execution and completion. The final seam acknowledgement concerns evidence in one workspace; it does not replace the separately approved Bloom workspace handoff.

## Structured errors

Each seam error returns `code`, `message`, `file`, `expected`, `observed`, `retryable`, `evidence` and `next_action`. Unknown observations are null. Result artifacts accompany executed failures in the attempt report.

| Code | Repair |
| --- | --- |
| `INSTRUCTION_PACK_INVALID` | Correct the named manifest, schema, template or plan field. |
| `INSTRUCTION_SCHEMA_UNSUPPORTED` | Use pack schema version 1. |
| `INSTRUCTION_OVERRIDE_INCOMPLETE` | Restore the complete application pack or remove the override deliberately. |
| `INSTRUCTION_UPGRADE_CONFLICT` | Compare original, local and package files and resolve each conflict. |
| `INSTRUCTION_DIGEST_CHANGED` | Review the edit and create a new revision. |
| `PLAN_REVISION_STALE` | Read the current revision or create a new one. |
| `PLAN_STEP_NOT_ALLOWED` | Complete the returned prerequisite; do not call POST directly. |
| `HANDLER_UNAVAILABLE` | Implement and register the typed adapter or step before selecting it. |
| `CLIENT_CAPABILITY_UNSUPPORTED` | Run on a worker with the required capability. Keep the check pending meanwhile. |
| `RUN_ALREADY_ACTIVE` | Reconnect to the returned run ID. |
| `LIFECYCLE_UNWRITABLE` | The attempt is saved. Make `.molly/lifecycle.jsonl` writable. With `--wait`, repeat the command with the same key to run the step. Otherwise the attempt is already queued, so read `status`. If its worker could not write the file either, the attempt stays active: run `resume`, which records it as `NOT_RUN`, and request the step with a new key. |

Existing errors identify unavailable packages/environments, invalid input, changed tests, incorrect RED reasons, missing artifacts and failed assertions. A client-supplied `passed` field is invalid input.
