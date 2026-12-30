# Wave 0 contracts

The shapes every wave 1 agent builds against: what Merry hands Molly, how Molly routes and reports a run, how messages and asks move, what the sweep's lists hold, and what a workflow stage may do. This folder is the same, byte for byte, in both repositories (`contracts/wave0/` in sifrious/molly and in sifrious/merry). Agent 0A owns it.

Check it:

```
php contracts/wave0/validate.php --autoload=/path/to/vendor/autoload.php
```

`validate.php` uses opis/json-schema 2.6.3, which both repositories already lock as a dependency of laravel/mcp; nothing new is installed. With no `--autoload` it uses the repository's own `vendor/autoload.php`. It checks every schema's fixtures (all must pass), every `invalid/` example (all must be rejected), the content hashes in the list fixtures, the frozen molly-mcp input schemas, and, in the Molly checkout, Molly's own recorded `task.json` and `accounting.json` files against the contracts that extend them. Exit 0 means every check held.

Decisions and rulings behind these files: [DECISIONS.md](DECISIONS.md). Everything assumed: [OPEN-QUESTIONS.md](OPEN-QUESTIONS.md). The three design sources, unchanged: [sources/](sources/).

## What is here

| File | What it is | Produced by | Read by |
| --- | --- | --- | --- |
| `schemas/common.schema.json` | Shared types: hashes, commits, ULIDs, run ids, repository paths, tiers, providers, the 16 lifecycle stages, the 25 `TrackStages` keys, sensitive areas, Tarpit findings, the failure fingerprint, citations, gaps, devices, persona references, the list snapshot header | 0A | every schema |
| `schemas/handoff.schema.json` | `handoff.json`: one change object Merry hands Molly after the test is locked (lifecycle stage 7). Carries a Molly task exactly as `molly-run` reads it | M2 | R2, R4, R5, R6, R7; M3 (handoff card) |
| `schemas/task.schema.json` | `task.v1`: one task in the nine lines Merry, Molly and a Linear ticket share (key, title, text, state, ticket, project, files, checks, links). In `handoff.json` as `shared_task`, and in what `molly:task --json` prints | M2, Molly | Molly, Merry |
| `task-states.json` | Which `task.v1` state each display status of a Molly task is | Molly | Molly, Merry |
| `schemas/routing-config.schema.json` | The routing thresholds, tier models, Claude transport, escalation ladder, budgets and sensitive path globs (decision 4: config, not code) | Mary, R2 ships the default | R2, R6 |
| `schemas/route.schema.json` | `route.json`: the router's decision for one attempt, with every input it read; or a refusal that becomes an ask. No model call | R2 | R1 (provider choice), R6, R7, M2, M3 (route card) |
| `schemas/space-message.schema.json` | The message envelope of Merry's message space: typed cards (handoff, route, verdict, error, shots, ask, decision) and free text (question, answer, note), with the ask's Agent Hub forward state and answer provenance | M3 (store, MCP tools), M2, M4, Molly through Merry's MCP tools | M3, M4, M7, I3 |
| `schemas/agent-hub-forward.schema.json` | One ask's forward to Agent Hub (`POST /api/v1/items`) and the answers that came back (`/api/v1/responses`) | M4 | M4, M7 |
| `schemas/list-seeders.schema.json` | List 1: seeders, per repository and commit, with content hashes | M5 | J3, J3b, I2 |
| `schemas/list-production-users.schema.json` | List 2: production test users, identifiers only. **Pending decision 5** | M6 | M6's guard, I2 |
| `schemas/list-screens.schema.json` | List 3: screens with their devices, default and capable personas | M5 | J3, J3b, V1, V2, I2 |
| `schemas/list-error-handling.schema.json` | List 4: each screen's failure paths | M6 | J3, J3b, I2 |
| `schemas/sweep-run.schema.json` | One sweep run over the lists: snapshot hashes read, matrix mode (decision 6 either way), budgets, cells with outcomes and gaps | J3, J3b (I2 joins them to the lists) | V1, J2, M7 |
| `schemas/workflow.schema.json` | The Molly workflow file as `load_workflow` reads it today, plus the new inference values, providers, stage types and the per-stage agent profile | R7 (owns the `workflow.rs` edit), with R1 for inference and providers | molly-run; R2, R4, R6 |
| `schemas/run-result.schema.json` | What `molly-core run` prints on stdout, by exit code, including the new budget stop and gate refusal | R6 (stop), R5 (gate refusal), R7 (tiers) | M2 |
| `schemas/attempt.schema.json` | One attempt record in `accounting.json`, with tier, provider and usage | R7 (from R1's `AttemptUsage`) | M2, Clever reports |
| `rust/provider.rs` | The provider trait, std only: Ollama, the Claude Code subscription, the metered API; tier and usage per attempt; secrets that never print | R1 (copied it into the new crate `molly-provider`; since wave 1 the crate is the source of truth and this file is a snapshot of the frozen contract) | R2, R4, R6, R7 |
| `exit-codes.json`, `exit-codes.md` | `molly-core run` exit codes, existing and new, with the gap string and `result.json` verdict Merry files for each | R5, R6 (new codes) | M2, J2 |
| `molly-mcp/engineering-tools.json` | The three tools the Rust `molly-mcp` serves by default, copied from `tool_list()` | Molly (existing) | M2 |
| `molly-mcp/php-tools-not-ported.json` | `molly_knowledge`, `molly_plan` (show) and `molly_verify` (latest, check_evidence): the schema PHP publishes, the stricter one its `handle()` enforces, and Merry's subset. **Ported behind `molly-mcp --read-tools` (R8)**; `inspect_permissions` is not ported | R8 | M2 |
| `fixtures/<schema>/` | `minimal.json`, `full.json`, `parity.json` (a realistic parity change: MOB-412's weight-log rule and its checkout consent sibling), plus extra cases | 0A | every agent's tests |
| `invalid/<schema>/` | At least two documents each schema must reject | 0A | every agent's tests |

## Versioning

Every document carries `schema_version`, a string `<contract>.v<major>`: `handoff.v1`, `task.v1` (its field is `schema`), `task-states.v1`, `route.v1`, `routing-config.v1`, `space-message.v1`, `agent-hub-forward.v1`, `list-seeders.v1`, `list-screens.v1`, `list-error-handling.v1`, `list-production-users.v1`, `sweep-run.v1`, `workflow.v1`, `run-result.v1`, `attempt.v1`, `molly-mcp-tools.v1`, `exit-codes.v1`.

Three documents exist today without one, and stay valid without it: a workflow file with no profile (`schema_version` becomes required once any stage has a profile), the run summary `molly-core run` prints at 703ad8e0, and the lease document of exit 4.

- A reader refuses a `schema_version` it does not know, and names it in the gap.
- Every schema has a revision, `major.minor`: 1.0 unless the schema file says otherwise in `x-revision`. An additive change (a new optional field, a new enum value, a new rule on a new field only) bumps the minor revision, keeps `schema_version` as it is, keeps every earlier fixture valid, and gets a CHANGELOG entry below. Readers built against an earlier revision keep working on documents that do not use the new fields.
- Adding an optional field is not a new version. Removing a field, renaming it, narrowing an enum, or making a field required is `v2`, and both versions are read until every producer moves.
- Schemas use `additionalProperties: false`, so a field not written here is a validation error, not a silent extra.

## A schema problem goes back to the contract owner

If a contract is wrong, missing a field, or cannot be built as written, the wave 1 agent stops changing the shape locally and reports it to 0A (or the coordinator, after wave 0) with the file, the field and the reason. 0A changes the schema here, the fixtures and the copy in the other repository in one commit, and both repositories take it. No agent edits `contracts/wave0/` on its own branch, and no agent ships a field that is not in the schema.

## The 16 stages and today's `TrackStages` keys

`handoff.json` and `route.json` name stages by the lifecycle's 16 (`common.schema.json#/$defs/lifecycle_stage`). Merry's tracks keep their 25 `TrackStages` keys (`#/$defs/track_stage_key`). This table is how they meet. Revision 5 (I1, wave 2) adds the track kind `parity`, whose 16 stages are the lifecycle stages by name, in order; the web-port, design and mobile kinds keep their keys and positions.

| # | Lifecycle stage | Owner | `TrackStages` key today | New? |
| --- | --- | --- | --- | --- |
| 1 | `arrive` | Merry | none (a `LoopArrival` row, before any track exists) | New as a stage; Arrival exists |
| 2 | `ingest` | Merry | none (`GraphCommit`) | New as a stage; ingest exists |
| 3 | `analyze` | Merry | none (change objects from laravel-change-breakdown and Anticipate) | New |
| 4 | `classify` | Merry | none | New (M1) |
| 5 | `confirm-mapping` | A person | `detect` (web-port) | Existing key |
| 6 | `prove-the-gap` | Merry | `test`, `seeder`, `v4-fails` (web-port); `reproduce` (mobile) | Existing keys |
| 7 | `lock-the-test` | A person | none; recorded on `v4-fails` evidence | New (R5's gate) |
| 8 | `tarpit-baseline` | Molly | none | New (R4) |
| 9 | `route` | Molly | none | New (R2) |
| 10 | `generate` | Molly | `v4-code` (web-port); `fix` (mobile); `build` (design) | Existing keys |
| 11 | `verify` | Molly | `v4-code` / `fix` / `build`, the same stage's evidence | Existing keys |
| 12 | `critique` | Molly | none | New (R4 delta) |
| 13 | `after-evidence` | Merry | `native-checks` (web-port); `check-the-area`, `web-check` (mobile); `visual-check`, `accessibility` (design) | Existing keys |
| 14 | `approve-and-land` | A person | `write-up`, `mr`, `linear`, `bundle` (closing); `sign-off` (design) | Existing keys |
| 15 | `watch` | Merry | `watch` (closing) | Existing key |
| 16 | `carry-over` | Merry | `carry-over` (closing) | Existing key |

Keys with no lifecycle stage: `spec`, `brand-rules`, `before` (design), `triage`, `cause` (mobile). They stay as they are. `handoff.json` `track.stage` is the key Molly's run is filed under: `v4-code`, `fix`, `build` or (revision 5) `generate`.

A `parity` track's hand-off is filed under `generate` (`handoff.json` `track.stage`), and Merry's Advance judges `tarpit-baseline`, `route` and `critique` from the journal entries of that one `molly-core run`, and `verify` from its `verdict.json`.

## How a parity change moves through these files

1. Merry (M2) writes `handoff.json` into `storage/app/merry/loop/track-{id}/{stage}/molly/` once the test is locked, with the Molly task inside it, and sends a `handoff` message (M3).
2. Molly reads the hand-off. R4's `tarpit.baseline` stage writes its receipt. R2's `route.select` stage writes `route-<attempt>.json` from the hand-off, the routing config, the baseline and R6's attempt ledger, and sends a `route` message.
3. The `agent.patch` stage asks the provider R1 built for the routed tier (`profile.model_source: route`). R3 applies every authorized file. R7 records an `attempt.v1` per request.
4. `molly-core run` exits with a code from `exit-codes.json` and prints `run-result.v1`. M2 maps it to `result.json` (`met` or `blocked`) and a gap, reads `verdict.json` and the journal, and sends a `verdict` message.
5. A refusal, a budget stop or a gate refusal becomes an ask: a `person_asks` row, an `ask` message and an Agent Hub forward (M4). Mary answers in Agent Hub (or in Merry); M4 writes the answer to `person_asks` and posts a `decision` or answer back.

Merry starts a run as a process:

```
molly-core run --task <dir>/task.json --workflow <workflow.yaml> \
  --evidence <evidence_root> --state <state_root> --run-id <run_id>
```

Always pass `--evidence`, `--state` and `--run-id` (defaults are relative to the working directory). Never pass `--demo`. Same `--run-id` resumes a killed run or replays a finished one.

## Routing rules

R2 checks these top down; the first match chooses the tier. `rules_matched` lists every rule whose condition holds, in this order, except `sonnet.default`, which is listed only when it is the chosen rule (it is the fallback). Values in `code` come from `routing-config.json`; the defaults are in `fixtures/routing-config/parity.json`.

| Order | Rule id | Condition | Result |
| --- | --- | --- | --- |
| 1 | `refuse.missing_field` | A hand-off field a later rule reads is missing or invalid, or the Tarpit baseline is `missing` or stale (always, whatever rule would match; stale: its `handoff_sha256` is not this hand-off's, or its `files` are not the hand-off's authorized files at their current content) | Refused, `missing_field`; ask, no model call |
| 2 | `refuse.budget` | `budget.attempts_per_task` or `budget.attempts_per_fingerprint` is spent | Refused, `budget_exhausted` |
| 3 | `refuse.opus_failed` | The previous attempt ran on Opus and failed (`escalation.opus_fail: ask`) | Refused, `escalation_exhausted` |
| 4 | `pinned` | `pinned_tier` is set (a person's decision). Revision 4: a pin never lowers the route of a change in a sensitive area (owner decision 2026-12-21). When rule 8 also holds, or any later rule that gives a higher tier, that tier is chosen, `rules_matched` still lists `pinned` first, and the reason names the pin. Revision 6: `decision_id` must name a `tier_pin` record in the decisions log (`molly-gate pin-tier`) whose `tier` is the tier, whose `task_id` and `repo` are the run's task, and whose `by.name` is `pinned_by` (`molly_gate::gate::resolve_pin`) | That tier, or the higher tier of a sensitive change |
| 5 | `opus.attempt` | `attempt.number >= opus.from_attempt` (3) | Opus |
| 6 | `escalate.sonnet_to_opus` | Sonnet failed `escalation.sonnet_fails_to_opus` times (2), or the last fingerprint repeated `escalation.same_fingerprint_to_opus` times (2) | Opus |
| 7 | `opus.files` | `authorized_files >= opus.min_authorized_files` (4) | Opus |
| 8 | `opus.sensitive` | Any sensitive area, from Merry's facts or a `sensitive_paths` glob | Opus |
| 9 | `opus.diverged` | Verdict `diverged` | Opus |
| 10 | `opus.person_mapping` | A person confirmed the mapping | Opus |
| 11 | `opus.tarpit_accidental` | The baseline found accidental complexity in a target file | Opus (stage 8 has already asked the person) |
| 12 | `escalate.haiku_to_sonnet` | Haiku failed `escalation.haiku_fails_to_sonnet` times (1) | Sonnet |
| 13 | `local.tier_zero` | `local.enabled`, `models.local` set, change kind in `local.change_kinds`, verdict `missing`, mapping confirmed by rule, no sensitive area, attempt 1, and the 1.1 limits: at most `local.max_authorized_files` files (default 1), at most `local.max_web_diff_lines` web diff lines (default `haiku.max_web_diff_lines`), a clean baseline unless `local.require_clean_tarpit_baseline` is false | Local (Ollama) |
| 14 | `haiku.small` | Every `haiku.*` condition: missing, 1 file mapped 1:1, Haiku change kind, web diff at most `max_web_diff_lines`, no sensitive area, clean baseline | Haiku |
| 15 | `sonnet.default` | Verdict `missing` and mapping confirmed by rule | Sonnet |
| 16 | `refuse.no_rule` | Nothing matched (possible only when a config turns an Opus rule off) | Refused, `no_rule_matched` |

**Attempts.** `attempt.number` is always `attempt.previous.length + 1`; `previous` lists every earlier attempt of the task, across runs, oldest first.

**Sensitive matches.** `inputs.sensitive_matches` has one entry per (authorized file, area) pair, in `authorized_files` order, then area in the routing config's `sensitive_paths` order. A hand-off sensitive fact that names the path and area comes first: its `source` is `handoff`. Otherwise `source` is `glob:<g>`, where `g` is the first glob of that area, in config order, that matches the path. Globs match ASCII case-insensitively; `**` matches zero or more whole segments and `*` any characters inside one segment. A hand-off fact with no path adds only to `inputs.sensitive_areas`, which is the union of the hand-off's areas and every matched area, in `sensitive_paths` order.

**Prices.** `routing-config` `prices` (1.1, optional) holds metered prices per model in US dollars per million tokens. R1 multiplies an `anthropic-api` reply's usage by them for `cost_usd`; a model with no entry has `cost_usd` null. `claude-code` never has a `cost_usd`; its CLI estimate goes in `usage.estimated_cost_usd`.

**Fixture pairs.** Every `fixtures/route/*.json` names a `fixtures/handoff/*.json` by `handoff_id`, and its `handoff_sha256` and `routing_config_sha256` are the SHA-256 of the bytes of that hand-off file and of `fixtures/routing-config/parity.json`. `validate.php` checks both.

With the defaults: 3 files route to Sonnet, 4 and 5 files to Opus (`fixtures/route/minimal.json`, `parity.json`, `five-files.json`). The provider for a Claude tier is `transport.claude` (`claude-code` by default); `local` is always Ollama.

**Who makes escalation run.** `route.json` only decides. The loop must come back to routing after a FAIL: `retry_to` and `when` are parsed by `workflow.rs` today and read by nothing. **R6 wires `retry_to` and `when`** in `next.rs` alongside its budgets, since the ladder counts the same attempts and fingerprints R6 keeps. **R3 delivers multi-file apply**: the run loop applies only `authorized_files[0]` today (`run.rs:103`), so any route for 2 or more files depends on R3. R3 merges before R6 (plan order).

## Workflow changes (R1 and R7 together; R7 owns the `workflow.rs` edit)

- `runtime.inference`: `local-only` (today), `claude`, `mixed`. `local-only` keeps everything enforced now: only Ollama is built, its URL must be loopback `http` (`model.rs` `check_local_model_url`), and no stage may take its model from a route. `claude` builds only Claude providers and needs no Ollama. `mixed` builds both.
- `runtime.providers`: optional list; defaults per inference mode are in `rust/provider.rs` `Inference::default_providers`. `anthropic-api` is built only when listed here **and** molly-settings `usage.allow_metered` is true; otherwise the run stops with `metered_not_allowed` (exit 5).
- New stage types, added to `KNOWN_STAGES` by R7: `route.select` (R2), `tarpit.baseline` and `tarpit.delta` (R4).
- `profile` on any stage: `model_source` (`route`, `stage`, `none`), `tools`, `write_paths`, `token_cap`, `output_schema`. Patch stages get no write tools: Molly applies edits itself. `request_timeout_s`, `keep_alive` and `warmup` stay patch-only, as today.
- R1 writes the providers in the new crate `molly-provider` from `rust/provider.rs`; R7 changes `workflow.rs` to accept the values above and builds the providers R1 supplies. R1 does not edit `workflow.rs`.

## Asks and Agent Hub (decision 1)

- Merry's `person_asks` is the store Merry works from. An ask from Merry or from Molly (through Merry's `merry_needs_you_ask` or an `ask` message) creates or updates the row with the same `key`.
- M4 forwards every row to Agent Hub with `POST /api/v1/items` (`agent-hub-forward.schema.json` `request`): `kind: needs_you`, `context: work`, `source: merry`, `idempotency_key: merry-ask:<person_asks.id>`, `session.id: merry-<repository>`, the question as `title` (cut at 200), choices as `suggestions` (cut at 80). The token comes from `MERRY_AGENT_HUB_TOKEN` and is never stored or logged.
- M4 reads answers from `GET /api/v1/responses`, claims, applies, then acks each. Mapping: `reply` → the text is the answer, and the choice index when it equals a suggestion; `approve` and `reject` → the answer is the action name, then the text if any; `done` → the text, or `done`; `snooze` and `retry` → nothing applied. Every applied answer records `via: agent_hub`, the response id and the action.
- When an ask is answered in Merry first (queue or space), M4 sends `done` for the Agent Hub item (`closed_from_merry`).
- Molly's PHP inbox, tasks UI, plans and tickets feed nothing in this flow. Agent Hub is read here, never changed.

## molly-mcp (decision 3)

Merry reads plans, knowledge and verify evidence through molly-mcp's read-only tools.

- **Ported today** (`molly-mcp/engineering-tools.json`): `molly_engineering_retrieve`, `molly_engineering_check`, `molly_engineering_read_source`, server `molly-engineering-readonly`, results `molly.engineering_*.v1`.
- **Ported behind `molly-mcp --read-tools` (R8, MME-9516)** (`molly-mcp/php-tools-not-ported.json`; the name is kept so references do not break): `molly_knowledge` (all of it), `molly_plan` (`show`; `create`, `answer` and `suggest` are refused with `TOOL_NOT_ALLOWED`), `molly_verify` (`latest`, `check_evidence`; the run operations are refused). `molly_verify` `inspect_permissions` is **not ported**, so Merry's subset is `latest` and `check_evidence`. `molly_verify` is Bloom M04 macOS evidence, not a parity run's verdict. Without `--read-tools` the server lists only the three engineering tools.
- Each read tool has `inputSchema`, exactly what PHP's Laravel MCP publishes, and `enforced_input_schema`, the stricter limits each PHP `handle()` enforces and R8's validators port. A client that follows `enforced_input_schema` is never refused for its shape. `read_tools_error_codes` lists the `molly.engineering_error.v1` codes the read tools add (`PLAN_NOT_FOUND`, `VERIFICATION_NOT_FOUND`, `CHECK_EVIDENCE_NOT_FOUND`, `GRAPH_STALE`, `KNOWLEDGE_*`, `GUIDE_SOURCE_*`); success results are PHP's arrays with no `schema` field.
- A parity run's verdict never comes from `molly_verify`: it comes from the exit code and stdout, `verdict.json` in the evidence folder, or `molly-core show <run-id> --json`.

## Names (no collisions with Merry today)

Merry already has `/messages` (a read-only feed), `App\Support\Messages`, `MessagesPage` and `messages-shell` (0C). The message space uses:

| Piece | Name |
| --- | --- |
| Table | `agent_messages` |
| Code | `App\Messages\Space\…` (M3), Livewire `app/Livewire/MessageSpace/…` (M7) |
| Route | `/space`, route name `space.index`; thread page `space.thread` |
| Reverb channel | private `space.{thread}`; event `space.message` |
| Daily log | `storage/app/merry/space/YYYY-MM-DD.jsonl` |
| MCP tools | `merry_message_send`, `merry_message_read`, `merry_message_threads` (Merry's; they never call molly-mcp) |
| Envelope | `space-message.v1` (not `merry-envelope-1`, which is the analysis Envelope) |
| Threads | `work.<slug>` (`work.track-412`, `work.task-mob-412-weight-log`), `direct.merry`, `direct.molly` |
| Flag and retention | `MERRY_MESSAGE_SPACE` (off by default), `MERRY_MESSAGES_KEEP_DAYS` (7); 20 agent messages per hour per work thread with no new evidence and no person message, then an ask |

## Content hashes (list snapshots)

- **Canonical JSON**: object keys sorted by byte order, arrays in order, no whitespace, slashes and Unicode unescaped, integers as integers (PHP: recursive `ksort(SORT_STRING)`, then `json_encode` with `JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION`). `validate.php` `canonical()` is the reference implementation.
- `item_sha256` = sha256 of the canonical item without its `item_sha256` field.
- `content_sha256` = sha256 of the canonical `items` array.
- One snapshot per repository, commit and list. `previous` names the snapshot it replaces, so drift between two is a diff of item hashes by key.
- `persona_repository` on every persona reference: patient-portal's personas live under `portal` (0D), so a screen in `patient-portal` can name a persona row in `portal` without a lookup by guess.

## Devices (decision 8)

`device.platform` is `web`, `ios` or `android`. The screen lists and the sweep produce only `web` and `ios`; `android` is accepted by the type so they can add it later without a schema change. The failed device run in a hand-off can be `ios` or `android`: Mary opened Android there on 2026-12-25.

## The fast shooter (decision 7)

V2 is a Rust crate inside the Merry repository, proposed at `tools/shooter/` with its own `Cargo.toml` (not a Cargo workspace member of Molly). It writes exactly what SnapTools' run directory holds: `manifest.json` `{"shots": [{"name", "file", "ok", "error", "platform"}]}` and the image files it names. `sweep-run.v1` cells point at those files.

## CHANGELOG

Newest first. Each entry is additive unless it says a fixture was wrong.

### Revision 10: one task format for Merry and Molly (2026-12-30)

Built on revision 9. Every earlier fixture is unchanged and still valid. Merry's copy also takes `run-result` and `validate.php` as Molly already had them (accounting schema 2).

Changed files: `schemas/common.schema.json`, `schemas/handoff.schema.json`, new `schemas/task.schema.json` with `fixtures/task/` and `invalid/task/`, new `task-states.json`, new `fixtures/handoff/shared-task.json`, new `invalid/handoff/shared-task-unknown-line.json`, `README.md`.

**common 1.4, task 1.0 (new)**
- `shared_task`: the nine lines Merry, Molly and a Linear ticket share, in one order. `needs` goes with `state` and is set only when the state is `needs_you`. It is a copy for reading. Each program keeps its own database.

**handoff 1.2**
- Optional `shared_task`: the task the hand-off began as. Before, the ticket was only in `track.ticket`, and the title, the to-do and what it is connected to were in no field. Its `files` equal `task.authorized_files`.
- A `molly-core` from before 1.2 refuses the new key, so Merry writes it only when `molly-core capabilities --json` prints `"shared_task": 1`.

### Revision 9: independent re-review of revision 8 (2026-12-22)

Built on revision 8. Every earlier fixture is unchanged and still valid.

Changed files: `schemas/gate-show.schema.json`, new `fixtures/gate-show/witness.json`, new `invalid/gate-show/unknown-witness-finding.json`, `schemas/run-result.schema.json` (description of `gate_refusal.gate_home` only), `README.md`.

**gate-show 1.1**
- `molly-gate show --witness` compares the log with its witness in the system log, as `audit --witness` does. A record the witness does not confirm is flagged `witness_mismatch`, a witness that cannot be read flags the document, the findings are listed in `witness`, and show exits 7. Without `--witness`, show does not read the witness and its `ok` says nothing about it: a consumer that needs the witness runs `audit --witness` or `show --witness`.

**run-result 1.4 (text only)**
- `gate_refusal.gate_home` that is missing (a binary before 1.4) or `null` counts as a different folder: hand nothing off. `molly-core capabilities` says the same of its `gate_home`.

### Revision 8: Merry's real-binary smoke test (2026-12-22)

Built on revision 7. Every earlier fixture is unchanged and still valid.

Changed files: new `schemas/gate-show.schema.json` with `fixtures/gate-show/` and `invalid/gate-show/`, `schemas/run-result.schema.json`, new `fixtures/run-result/gate-home.json`, `README.md`.

**gate-show 1.0 (new)**
- `molly-gate show` runs the same per-record checks as `molly-gate audit`. Each record carries `flags` (`not_attested` when it has no `by.ancestry` or no tty confirmation); the document says `status: flagged` and show exits 7 when any record shown is flagged, as audit does. A reader that runs only `show` is no longer told `ok` about a log audit flags.

**run-result 1.4**
- `gate_refusal` gains optional `gate_home`: the real path of the gate folder the check read (`~/.molly/gate` of the account, from the user database). `molly-core capabilities --json` prints the same path as `gate_home` (`resources/contracts/molly-core/capabilities.schema.json`). `molly-core run` takes no gate folder from its caller; a caller that audits another folder must not hand off.

### Revision 7: Molly second cold review (2026-12-22)

Built on revision 6. Every earlier fixture is unchanged and still valid.

Changed files: `schemas/run-result.schema.json`, `exit-codes.md`, `README.md`, new `fixtures/run-result/state-warning.json`.

**run-result 1.3**
- The summary gains optional `warnings`, a list of `{code, folder, detail}`. Its one code, `state_folder_unidentified`, names a folder in the state root that holds model requests and cannot say which task it belongs to. Anybody who can write the state root can make one, so it is counted against no task and stops nothing; `molly-core state quarantine <folder>` moves it to `<state>/.quarantine/`.
- The stop reason `state_folder_unidentified` (1.2) stays in the enum for readers but is no longer written.

### Revision 6: Molly cold review (2026-12-22)

Built on revision 5 unchanged. Every earlier fixture is unchanged and still valid.

Changed files: `schemas/run-result.schema.json`, `exit-codes.json`, `exit-codes.md`, `README.md`.

**run-result 1.2**
- `stop_reason` gains `state_folder_unidentified` (exit 5): a run folder in the state root holds model requests and cannot say which task it belongs to, so the run cannot count this task's attempts. The detail names the folder. Before, such a folder stopped every task as `task_attempts_exhausted`.

**Routing rule 4**
- A pin's `decision_id` names a `tier_pin` record bound to the task and repository (`molly-gate pin-tier`), no longer a `choice` record. A hand-off with `mapping.confirmed_by: "person"` needs a `mapping_confirmation` record (`molly-gate confirm-mapping`) by that person for its native files.

### Revision 5: Merry wave 2, I1 (2026-12-22)

Built on Molly's revision 4 unchanged. Merry's wave 1 integration had numbered its Classify change common 1.2, independently of revision 4's common 1.2; it is folded in here as common 1.3, with the parity track kind I1 added. Every earlier fixture is unchanged and still valid.

Changed files: `schemas/common.schema.json`, `schemas/handoff.schema.json`, `schemas/sweep-run.schema.json`, `README.md`, new `fixtures/handoff/device-check.json`, new `fixtures/sweep-run/status-and-window.json`, new `invalid/handoff/parity-stage-not-generate.json`, new `invalid/sweep-run/unknown-status.json`.

**common 1.3** (Merry integration, I1)
- `classify_verdict` gains `device_check` (Merry wave 1 integration, first written there as 1.2): in a repository whose web and native code share one branch, a change that reaches a native-rendered screen, or a web page the app shows in its `WebPageScreen`, goes on to device checks. It is neither a stop verdict nor, by itself, a hand-off verdict.
- `track_kind` gains `parity`: a Merry track whose 16 stages are the lifecycle stages in order.
- `track_stage_key` gains the parity kind's 14 opening keys: `arrive`, `ingest`, `analyze`, `classify`, `confirm-mapping`, `prove-the-gap`, `lock-the-test`, `tarpit-baseline`, `route`, `generate`, `verify`, `critique`, `after-evidence`, `approve-and-land`.

**handoff 1.1** (I1)
- `track.stage` gains `generate`, the stage a parity track's hand-off is filed under.
- `change.verdict` gains `device_check`. Merry writes such a hand-off only after the device run at `prove-the-gap` failed with before shots, which `gap_proof` records. Molly's router (R2) has no rule that names `device_check`; until it adds one, such a hand-off falls to `refuse.no_rule` or `sonnet.default` depending on how R2 reads an unknown verdict (see `docs/loop/wave2/requests/i1-to-molly.md` in Merry).
- New fixture `device-check.json`. New rejected example `parity-stage-not-generate`.

**sweep-run 1.4** (I2, folded in by I1)
- Optional top-level `status`, `complete` or `incomplete`. Merry records it in `sweeps.budget.status`: `complete` only when no gap is open and every selected cell was shot.
- `snapshots.screens` may be null, for a sweep that planned from the route map because no screens list was stored (gap `screens_list_missing`).
- The cell `gap` enum gains `sweep_window_exceeded`. Merry today records a cell the window did not reach as `snap_pending` with `sweep_window_exceeded` in the cell's `gaps`.
- New fixture `status-and-window.json`. New rejected example `unknown-status`.

### Merry wave 1 integration (2026-12-21), superseded by revision 5

Kept as Merry wrote it on `wave1/integration`; its number clashed with revision 4's common 1.2, so revision 5 renumbers it common 1.3.

**common 1.2 (Merry)**
- `classify_verdict` gains `device_check`: in a repository whose web and native code share one branch, a change that reaches a native-rendered screen goes on to device checks. It is neither a stop nor a hand-off verdict; `handoff.schema.json` still takes only `diverged` and `missing`. (Revision 5 lets it reach a hand-off after a failed device run.)

### Revision 4: wave 1 integration (2026-12-21)

From `contract-issues/r4.md` and `r7.md` (Molly), `m4.md`, `m6.md` item 5 and `v1.md` (Merry), and the owner's pin decision. Every earlier fixture is unchanged and still valid, except where a rejected example now fails for one more reason.

Changed files: `schemas/workflow.schema.json`, `schemas/common.schema.json`, `schemas/attempt.schema.json`, `schemas/sweep-run.schema.json`, `schemas/agent-hub-forward.schema.json`, `rust/provider.rs` (rustfmt only), `README.md`, and the fixtures listed below.

**workflow 1.1** (R7)
- `runtime.max_file_bytes`: optional integer, 1 to 1048576; absent means 65536. A larger file in a reply is refused as `file_too_large`.
- A deterministic stage (`graph.retrieve`, `verification.independent`, `evidence.finalize`, `route.select`) may not name a `model`.
- An MCP tool in `profile.tools` must be a tool of `molly-engineering`, named exactly: `^mcp__molly-engineering__[A-Za-z0-9_]+$`. No `*`, no other server. This narrows the type, as asked; no valid fixture used another server.
- `profile.write_paths` refuses whitespace.
- New fixture `max-file-bytes.json`. New rejected examples `max-file-bytes-over-1-mib`, `model-on-deterministic-stage`, `mcp-tool-of-another-server`, `mcp-tool-wildcard`, `write-path-with-space`.

**common 1.2** (R4, R7)
- `provider` gains `none`: an attempt that called no model, the tier-zero patch step.
- `tarpit_finding` gains optional `observations`, the check F observation ids (`f-` and 16 hex digits) the finding cites (PR #159).
- `tarpit_finding.line` is at least 1, as PHP's validator requires. This narrows the type; no fixture used 0.

**attempt 1.2** (R7)
- Provider `none` requires tier `local`, model `tier-zero`, `cost_class` `local` and a null `cost_usd`. Molly still writes a tier-zero attempt as provider `ollama` with model `tier-zero`, which stays valid.
- New fixture `tier-zero.json`. New rejected examples `none-provider-with-a-model`, `none-provider-on-sonnet`.

**sweep-run 1.3** (M6, V1)
- `production_guard_code` gains the 15 codes M6's guard added after both reviews: `registry_tampered`, `commit_mismatch`, `routes_not_modeled`, `excluded_route_unmatched`, `query_not_allowed`, `middleware_unread`, `handler_unread_call`, `model_events`, `component_unread`, `view_unresolved`, `view_runs_script`, `registry_header_unapproved`, `event_listener`, `view_composer`, `policy_unread` (44 in all).
- The cell `gap` enum gains `snap_run_unconfirmed` (J3b's `SweepIosShots`: the assistant did not answer the start of a snap run and its run list could not be read).
- `compare` gains optional `cause`: null or `persona_changed`, the cell's persona changed between the baseline and the shot, so `visual_change_without_code_change` is not raised.
- New fixtures `production-guard-1-3.json`, `compare-cause.json`, `snap-run-unconfirmed.json`. New rejected examples `production-refused-unknown-1-3-code`, `compare-unknown-cause`.

**agent-hub-forward 1.1** (M4)
- A `responses[]` entry gains optional `input` (the channel, a string of at most 32 characters, or null) and `skipped` (null, `not_a_person` or `not_a_choice`).
- New fixture `input-and-skipped.json`. New rejected example `unknown-skipped`.

**route** (no schema change)
- README rule 4: a pin never lowers the route of a change in a sensitive area, and its `decision_id` resolves against the decisions log.

**rust/provider.rs**: reformatted with rustfmt (R4 item 5); no change in meaning.

Not done in revision 4, kept as open issues:
- A schema for Tarpit receipts (`tarpit-baseline.v1`, `tarpit-delta.v1`; R4 item 3). `route.json` quotes their hash; the documents are defined by `crates/molly-tarpit/src/baseline.rs` and `delta.rs`.
- An output schema on the provider `Request` (R4 item 4). Tarpit does not need it, and `crates/molly-provider` is the source of truth for the struct.
- M4's `input` on `space-message` `answer_provenance` and the decision payload; J3b's `ios_seconds` (already covered by `budget.seconds_*` in sweep-run 1.1); M6 items 4 and 6 (`header_sha256`, verdict `account`, `tenant`, `commit`).

### Wave 1 contract issues (2026-12-21)

From `contract-issues/r1.md`, `r2.md`, `r5.md`, `r6.md`, `r8.md` (Molly) and `m6.md` (Merry), and their reviewers.

**common 1.1**
- `repo_path` and `repo_glob` refuse a backslash and every control character (U+0000 to U+001F, U+007F). This narrows the type, as asked; no fixture used either.
- The `repo_glob` description now says how `**` and `*` match, and that sensitive-path globs match ASCII case-insensitively.
- `model_id` accepts one bracketed variant at the end, such as `claude-opus-5-5[1m]`.

**routing-config 1.1**
- `local` gains optional `max_authorized_files`, `max_web_diff_lines` and `require_clean_tarpit_baseline`, with defaults (README "Routing rules", rule 13).
- New optional `prices`, keyed by model id: `{input_per_mtok, output_per_mtok, cache_read_per_mtok?, cache_write_per_mtok?, as_of?}`.
- `sensitive_paths` text: case-insensitive match and the match precedence.
- New fixture `prices-and-limits.json`. New rejected examples: `negative-price`, `tier-zero-no-files`.

**route 1.1**
- `inputs.tarpit_baseline` gains optional `handoff_sha256` and `files [{path, sha256}]`. Its text now says a missing baseline always refuses, and a stale one counts as missing (README rule 1).
- Descriptions now state:
  - `attempt.number == previous.length + 1`
  - the `sensitive_matches` precedence: a hand-off fact first, then the first matching glob in config order
  - `rules_matched` lists `sonnet.default` only when it is the chosen rule
- **Fixtures that were wrong, now fixed:**
  - Every `fixtures/route/*.json` now carries the real SHA-256 of its paired hand-off file and of `routing-config/parity.json`.
  - `route/full.json` `sensitive_matches` follows the precedence and now includes `app/Livewire/Native/Checkout.php` (payments, `glob:app/Livewire/**/Checkout*.php`). The middleware and the migration are sourced `handoff`.
  - `route/five-files.json` and `route/refused-missing-baseline.json` now pair with the new `handoff/five-files.json` and `handoff/refused-missing-baseline.json`.
  - Each route's baseline carries `handoff_sha256` and `files`.
  - The fingerprint digest in `route/full.json` is the real one (below).
- `validate.php` now checks every route fixture's pairing and both hashes.
- New rejected example: `baseline-file-backslash`.

**handoff**: no schema change beyond common.
- New fixtures `five-files.json` and `refused-missing-baseline.json`.
- New rejected examples `backslash-path` and `control-character-glob`.
- R5 note: `test_lock.decision_id` in the fixtures (`dec-0412-lock`) is illustrative. M2 copies `test_lock` from `molly-gate lock-test` output unchanged, whose ids look like `dec-000001-test_lock`.

**Fingerprint (all schemas)**
- The digest in `run-result/full.json`, `route/full.json` and `invalid/run-result/stop-with-pass.json` was a placeholder. It is now `376c22e663cca10376528c3a9903a003f29e7ca650b3977c2075c0f9caf2214a`, PHP's `hash('sha256', json_encode($inputs, JSON_UNESCAPED_SLASHES))`, which agrees with R6's parity corpus.
- `validate.php` now checks every fingerprint in every valid fixture.

**run-result 1.1, exit-codes 1.1**
- Exit 6 gains gate code `DECISION_LOG_INVALID` (R5): the decisions log failed `molly-gate`'s checks; the command is `molly-gate audit`. New fixture `gate-decision-log.json`.
- Provider errors have no exit code of their own (exit-codes.md):
  - `rate_limited` with no fallback is exit 5 `usage_window_exhausted`; `token_cap` is exit 5 `token_cap_reached`.
  - `unavailable` and `timeout` end the run `NOT_RUN`, exit 3, with blocker `local_model_unavailable`.
  - `invalid` and `unsupported` are `invalid_output`, and the verdict decides the code.
  - `interrupted` resumes under the same `--run-id`.

**attempt 1.1**
- `usage` gains optional `estimated_cost_usd`: the `claude-code` CLI's `total_cost_usd`, never counted as spend.
- New fixture `estimated-cost.json` (with model `claude-opus-5-5[1m]`). New rejected example `model-two-variants`.

**list-production-users 1.1**
- Items gain optional `key` and `item_sha256`; drift is then a diff of item hashes by key.
- New fixture `keyed.json`. New rejected example `key-with-spaces`.
- `minimal.json` is byte for byte unchanged.

**list-error-handling** (no schema change)
- **Fixture that was wrong:** the Livewire validation path of `weight.log` in `full.json` and `parity.json` ends in `status: null`, not 422; a browser sees a re-render. Item and content hashes are recomputed.

**sweep-run 1.2**
- The cell `gap` enum gains `production_refused`, `snap_run_died`, `snap_run_stopped`, `snap_run_failed`, `no_behaviors` and `no_personas`.
- A `production_refused` entry in cell `gaps` must name the read-only guard's verdict code in `subject` (`#/$defs/production_guard_code`, the 29 codes of M6's `ProductionReadOnlyGuard`). A cell whose `gap` is `production_refused` must carry such an entry.
- New fixture `production-refused.json`. New rejected examples: `production-refused-without-verdict`, `production-refused-unknown-verdict`, `production-refused-no-gaps`.

**molly-mcp-tools 1.1** (`php-tools-not-ported.json`)
- `molly_knowledge`, `molly_plan` (show) and `molly_verify` (latest, check_evidence) are marked ported behind `molly-mcp --read-tools` (R8); `inspect_permissions` is not ported.
- `inputSchema` is now exactly PHP's published schema. The stricter limits moved to `enforced_input_schema`, and `annotations` is what PHP publishes.
- Merry's `molly_verify` subset drops `inspect_permissions`.
- New `read_tools_flag` and `read_tools_error_codes`.

**rust/provider.rs**: unchanged. Since wave 1 it is a snapshot; `crates/molly-provider` is the source of truth (R1).

### sweep-run 1.1 (2026-12-21, additive; `schema_version` stays `sweep-run.v1`)

Asked for by J3b (`docs/loop/wave1/contract-issues/j3b.md`), V1 (`docs/loop/wave1/contract-issues/v1.md`) and the Opus reviewer of V1. Every 1.0 fixture is unchanged and still valid.

- **Cell `outcome`**: the description now says `shot` means taken and not compared; `unchanged` and `changed` mean compared against the baseline. No enum change.
- **Cell `gaps`** (new, optional): an array of `common.schema.json#/$defs/gap` (`code`, `message`, optional `count` and `subject`), allowed on every outcome, so a `shot` can carry `baseline_missing` and `code_changes_unknown` and a `changed` cell can carry `code_changes_unknown`. The single `gap` field is unchanged: required for `gap` and `skipped`, null otherwise.
- **Cell `gap` enum**, new values:
  - V1: `baseline_missing`, `shot_missing`, `page_unreachable_by_graph`, `code_changes_unknown`, `images_unreadable`, `images_too_large`, `code_range_mismatch`
  - J3b: `ios_build_missing`, `ios_build_failed`, `ios_portal_unreachable` (`persona_login_failed` and `persona_missing` were already in 1.0)
  - J3: `persona_repository_mismatch`, `behaviors_unapproved`, `default_persona_unknown`, `default_persona_fallback` (`snap_pending` was already in 1.0), plus the codes J3's branch also emits: `snap_run_missing`, `sweep_shooter_missing`, `sweep_shooter_unknown`, `pages_need_parameters`, `graph_missing`, `diff_unavailable`, `tip_unavailable`
- **Cell `baseline_commit`** (new, optional): the commit the baseline shot was taken at, or null.
- **Cell `compare`** (new, optional, `#/$defs/compare`): V1's record, tag `schema: "merry-compare-1"`.
  - `space {scale, width, height}`: the coordinate space of the regions (ImageDiff's scaled width and height; `scale` is scaled width over the shot's width).
  - `regions [{x, y, width, height, changed, ratio}]`
  - `code {from_commit, to_commit, baseline_commit, known, why?, paths, global_only, reaches_page}`; `known: false` requires empty `paths`, and `known: true` requires both commits.
  - `findings [{code, message, subject}]`, where `code` is `visual_change_without_code_change` or `code_change_without_visual_change`.
  - Optional `threshold` and `sizes_differ`.
  - The cell's `diff_ratio`, `baseline_commit` and `gaps` carry the ratio, the baseline and the compare gaps; V1's `key`, `page`, `persona`, `device`, `shot` and `baseline` are not repeated inside `compare`.
- **`budget`** gains optional `seconds_available`, `seconds_per_screen` and `seconds_used` (numbers, at least 0, or null) for the iOS time budget; `screens` still counts cells.
- New fixtures: `fixtures/sweep-run/first-sweep-gaps.json`, `compare-v1.json`, `ios-time-budget.json`.
- New rejected examples:
  - `invalid/sweep-run/skipped-with-gaps-array-only.json`
  - `shot-with-stopping-gap.json`
  - `cell-gap-without-message.json`
  - `compare-wrong-tag.json`
  - `unknown-code-with-paths.json`
  - `unknown-finding-code.json`
  - `regions-without-space.json`
  - `negative-seconds.json`
