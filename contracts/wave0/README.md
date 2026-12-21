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
| `rust/provider.rs` | The provider trait, std only: Ollama, the Claude Code subscription, the metered API; tier and usage per attempt; secrets that never print | R1 (moves it into the new crate `molly-provider`) | R2, R4, R6, R7 |
| `exit-codes.json`, `exit-codes.md` | `molly-core run` exit codes, existing and new, with the gap string and `result.json` verdict Merry files for each | R5, R6 (new codes) | M2, J2 |
| `molly-mcp/engineering-tools.json` | The three tools the Rust `molly-mcp` serves today, copied from `tool_list()` | Molly (existing) | M2 |
| `molly-mcp/php-tools-not-ported.json` | `molly_knowledge`, `molly_plan` (show only) and `molly_verify` (read operations only) from PHP: the answer key for the Rust port. **Not yet ported in Rust (MME-9516)** | R8 (proposed, below) | M2 |
| `fixtures/<schema>/` | `minimal.json`, `full.json`, `parity.json` (a realistic parity change: MOB-412's weight-log rule and its checkout consent sibling), plus extra cases | 0A | every agent's tests |
| `invalid/<schema>/` | At least two documents each schema must reject | 0A | every agent's tests |

## Versioning

Every document carries `schema_version`, a string `<contract>.v<major>`: `handoff.v1`, `route.v1`, `routing-config.v1`, `space-message.v1`, `agent-hub-forward.v1`, `list-seeders.v1`, `list-screens.v1`, `list-error-handling.v1`, `list-production-users.v1`, `sweep-run.v1`, `workflow.v1`, `run-result.v1`, `attempt.v1`, `molly-mcp-tools.v1`, `exit-codes.v1`.

Three documents exist today without one, and stay valid without it: a workflow file with no profile (`schema_version` becomes required once any stage has a profile), the run summary `molly-core run` prints at 703ad8e0, and the lease document of exit 4.

- A reader refuses a `schema_version` it does not know, and names it in the gap.
- Adding an optional field is not a new version. Removing a field, renaming it, narrowing an enum, or making a field required is `v2`, and both versions are read until every producer moves.
- Schemas use `additionalProperties: false`, so a field not written here is a validation error, not a silent extra.

## A schema problem goes back to the contract owner

If a contract is wrong, missing a field, or cannot be built as written, the wave 1 agent stops changing the shape locally and reports it to 0A (or the coordinator, after wave 0) with the file, the field and the reason. 0A changes the schema here, the fixtures and the copy in the other repository in one commit, and both repositories take it. No agent edits `contracts/wave0/` on its own branch, and no agent ships a field that is not in the schema.

## The 16 stages and today's `TrackStages` keys

`handoff.json` and `route.json` name stages by the lifecycle's 16 (`common.schema.json#/$defs/lifecycle_stage`). Merry's tracks keep their 25 `TrackStages` keys (`#/$defs/track_stage_key`). This table is how they meet. I1 wires the new ones in wave 2.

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

Keys with no lifecycle stage: `spec`, `brand-rules`, `before` (design), `triage`, `cause` (mobile). They stay as they are. `handoff.json` `track.stage` is the key Molly's run is filed under: `v4-code`, `fix` or `build`.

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

R2 checks these top down; the first match chooses the tier, and every rule whose condition holds is listed in `rules_matched`. Values in `code` come from `routing-config.json`; the defaults are in `fixtures/routing-config/parity.json`.

| Order | Rule id | Condition | Result |
| --- | --- | --- | --- |
| 1 | `refuse.missing_field` | A hand-off field a later rule reads is missing or invalid, or the Tarpit baseline is `missing` | Refused, `missing_field`; ask, no model call |
| 2 | `refuse.budget` | `budget.attempts_per_task` or `budget.attempts_per_fingerprint` is spent | Refused, `budget_exhausted` |
| 3 | `refuse.opus_failed` | The previous attempt ran on Opus and failed (`escalation.opus_fail: ask`) | Refused, `escalation_exhausted` |
| 4 | `pinned` | `pinned_tier` is set (a person's decision) | That tier |
| 5 | `opus.attempt` | `attempt.number >= opus.from_attempt` (3) | Opus |
| 6 | `escalate.sonnet_to_opus` | Sonnet failed `escalation.sonnet_fails_to_opus` times (2), or the last fingerprint repeated `escalation.same_fingerprint_to_opus` times (2) | Opus |
| 7 | `opus.files` | `authorized_files >= opus.min_authorized_files` (4) | Opus |
| 8 | `opus.sensitive` | Any sensitive area, from Merry's facts or a `sensitive_paths` glob | Opus |
| 9 | `opus.diverged` | Verdict `diverged` | Opus |
| 10 | `opus.person_mapping` | A person confirmed the mapping | Opus |
| 11 | `opus.tarpit_accidental` | The baseline found accidental complexity in a target file | Opus (stage 8 has already asked the person) |
| 12 | `escalate.haiku_to_sonnet` | Haiku failed `escalation.haiku_fails_to_sonnet` times (1) | Sonnet |
| 13 | `local.tier_zero` | `local.enabled`, `models.local` set, change kind in `local.change_kinds`, no sensitive area, attempt 1 | Local (Ollama) |
| 14 | `haiku.small` | Every `haiku.*` condition: missing, 1 file mapped 1:1, Haiku change kind, web diff at most `max_web_diff_lines`, no sensitive area, clean baseline | Haiku |
| 15 | `sonnet.default` | Verdict `missing` and mapping confirmed by rule | Sonnet |
| 16 | `refuse.no_rule` | Nothing matched (possible only when a config turns an Opus rule off) | Refused, `no_rule_matched` |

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
- **Not yet ported in Rust (MME-9516)** (`molly-mcp/php-tools-not-ported.json`): `molly_knowledge` (read-only, all of it), `molly_plan` (Merry uses `show` only), `molly_verify` (Merry uses `latest`, `check_evidence`, `inspect_permissions` only; it is Bloom M04 macOS evidence, not a parity run's verdict). `tool_descriptors.rs:44` and the `*_input.rs` validators are `todo!()`.
- **Proposed owner, an addition to the plan: a new wave 1 agent R8 "molly-mcp read tools"** (Sonnet, size S, owns `crates/molly-mcp/src/{tool_descriptors,knowledge_input,plan_input,verify_input}.rs`). It ports these three tools' input schemas and validation to match the PHP answer key here, read operations only. If the plan keeps 23 agents, R7 takes it after its own work.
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

`device.platform` is `web`, `ios` or `android`. Only `web` and `ios` are produced now; `android` is accepted by the type so it can be added later without a schema change. No producer emits it until Mary says so.

## The fast shooter (decision 7)

V2 is a Rust crate inside the Merry repository, proposed at `tools/shooter/` with its own `Cargo.toml` (not a Cargo workspace member of Molly). It writes exactly what SnapTools' run directory holds: `manifest.json` `{"shots": [{"name", "file", "ok", "error", "platform"}]}` and the image files it names. `sweep-run.v1` cells point at those files.
