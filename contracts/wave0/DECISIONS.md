# Decisions behind the wave 0 contracts

Mary's answers to the wave 0 decisions, as the coordinator gave them to agent 0A on 2026-12-21, recorded verbatim. They are final. Where a source document disagrees, the decision wins (see "Sources and decisions" below). Decisions 5 and 6 are not answered yet.

## Mary's decisions

1. Agent Hub (/inbox, /api/v1) is the home where Mary answers asks. Asks are raised in Merry (its Needs you and the message space stay the working surface) and Merry forwards every ask to Agent Hub; agent M4's bridge keeps them in step. Molly's PHP inbox, tasks UI, plans and tickets are retired for this flow and not ported.
2. Claude transport: both. Claude Code subscription (the `claude` process) is the default adapter and the metered Messages API is a second adapter; Ollama stays. A Claude-only setup is valid. Keys come from the environment and are never logged.
3. molly-mcp stays in the flow: Merry starts a run with the `molly-core run` process and reads its exit codes, journal and verdict; Merry uses molly-mcp's existing read-only tools for plan, knowledge and verify queries. Freeze both the exit codes and the schemas of the molly-mcp tools Merry uses.
4. Routing: Opus when the hand-off authorizes 4 or more files, or touches a sensitive area (auth, payments, patient data, migrations, production guards, human gates), and on the third attempt; otherwise Sonnet; Haiku for the tier named in the plan. Thresholds and the sensitive path list live in a config block, not in code.
7. The fast shooter (V2) is a Rust crate inside the Merry repository, a tool of Merry's, writing the same output files as SnapTools.
8. Mobile targets: iOS simulator only; keep the device field open so Android can be added later.
   Changed on 2026-12-25: Mary turned on failed Android runs for the hand-off's failed device run. The screen lists and the sweep stay on web and the iOS simulator.

Not answered yet:

5. Whether a production test account list exists, and which repositories get a production sweep. Every production field is marked "pending decision 5" (`list-production-users.schema.json`, `sweep-run.schema.json` `budget.production`).
6. The size of the half-hour sweep. `sweep-run.schema.json` `matrix.mode` holds either answer (`default_persona` or `full_matrix`), and the screen list stores both a default persona and every capable persona per screen.

## Decision 4 as reconciled with the lifecycle page; file threshold awaiting Mary's confirmation

Coordinator ruling 2: routing uses the lifecycle page's full rule set (verdict; how the mapping was confirmed; sensitive area; Tarpit baseline result; change kind; pinned tier; the escalation ladder; 3 attempts per task; "no rule matches or a field is missing → ask, no model call"). Decision 4 applies only where it differs:

- **Opus file threshold: 4 or more native files** (the lifecycle page says "more than 5"). Sonnet's band is therefore 2 to 3 files. The value is `routing-config.json` `opus.min_authorized_files: 4`, a config value, not code. **Awaiting Mary's confirmation.**
- **Opus on the third attempt** (`opus.from_attempt: 3`), in addition to the lifecycle's escalation ladder.
- **Sensitive areas are the union** of decision 4 (auth, payments, patient data, migrations, production guards, human gates) and the lifecycle page (sync, app state).
- "Haiku for the tier named in the plan" is read as the lifecycle page's Haiku rule: verdict missing, one native file mapped 1:1, change kind copy, config, translation or validation rule, small web diff, no sensitive area, clean Tarpit baseline.

## Coordinator rulings (binding on these contracts)

1. The lifecycle's 16 stages are the stage vocabulary for `handoff.json` and `route.json`; README.md maps each to today's `TrackStages` keys and marks the new ones.
2. Routing, as above.
3. Asks: decision 1 wins over the message-space design. Merry's `person_asks` (Needs you) stays the store Merry works from. Each ask is forwarded to Agent Hub `/api/v1` and the answer comes back from there. The envelope carries the Agent Hub item id, the forward state and the answer's provenance. The in-Merry space may still show and answer asks; M4's bridge keeps both in step. Molly's inbox feeds nothing.
4. Tarpit checks A to G are defined by Molly's `src/Agents/TarpitReviewer.php` (and PRs #158/#159 for check F).
5. The message-space MCP tools (`merry_message_send`, `merry_message_read`, `merry_message_threads`) are Merry's and stay. They are separate from `molly-core run` and from molly-mcp. The design's open question 4 is answered by decision 3.

Findings from 0B, 0C and 0D the contracts follow:

- molly-mcp in Rust serves 3 read-only tools; the PHP tools Merry needs (`molly_knowledge`, `molly_plan`, `molly_verify`) are frozen from PHP and marked "not yet ported in Rust (MME-9516)".
- `workflow.rs` refuses any `runtime.inference` other than `local-only`; the new values are a joint R1 and R7 change, with R7 owning the `workflow.rs` edit.
- The run loop applies only `authorized_files[0]`; R3 delivers multi-file apply. `retry_to` and `when` are parsed but never read; R6 wires them.
- The failure fingerprint uses the fields of `src/Actions/FingerprintRunFailure.php`.
- Merry has no iOS sweep shooter, and patient-portal personas live under repository `portal`; `persona_repository` expresses that.
- Merry already has `/messages`, `App\Support\Messages`, `MessagesPage` and `messages-shell`; the new space uses other names (README.md "Names").
- `TrackStages` defines 25 keys; every handoff stage maps to a real key or is marked new.

## Sources and decisions: where they disagree

The three sources are copied unchanged in `sources/`. Each place they disagree with a decision or a finding, and what the contracts froze:

| Source says | Contracts freeze | Why |
| --- | --- | --- |
| Lifecycle: Opus for "more than 5 native files"; Sonnet "2 to 5" | Opus at 4 or more; Sonnet 2 to 3; `opus.min_authorized_files` in config | Decision 4 |
| Lifecycle: sensitive = auth, payments, sync, migrations, app state | Union with patient data, production guards, human gates | Decision 4 adds areas; the lifecycle's are kept |
| Lifecycle: escalation only by FAIL count and fingerprint | Plus Opus from the third attempt | Decision 4 |
| Lifecycle ("Molly with Claude only"): `runtime.agent` accepts `claude` in PHP's ConfigureAgent | The Rust workflow's `runtime.inference` gets `claude` and `mixed`; PHP's setting is not part of these contracts | The Rust loop is what Merry runs (decision 3) |
| Lifecycle: "route down a tier, or wait, when the Claude Code block is close to its limit" | Not routed down; the run stops with `usage_window_exhausted` (exit 5) unless `transport.fallback` allows the metered API | A silent down-tier would change which model wrote the code without a rule in route.json; see OPEN-QUESTIONS.md |
| Message space: "Molly's inbox items (run, task, plan, ticket) appear as asks through an adapter" | No adapter; Molly's inbox feeds nothing | Decision 1, ruling 3 |
| Message space open question 1: Merry's Needs you is the home | Agent Hub is where Mary answers; `person_asks` stays Merry's working store; every ask is forwarded | Decision 1 |
| Message space open question 4: one MCP surface | molly-mcp stays for Merry's reads; space tools are Merry's | Decision 3, ruling 5 |
| Message space: thread `work:MOB-104`, channel `messages.{thread}` | Thread `work.<slug>` (`work.track-412`), channel `space.{thread}` | Pusher channel names cannot contain `:`; `messages` collides with Merry's existing feed (0C) |
| Message space: log at `storage/messages/YYYY-MM-DD.jsonl` | `storage/app/merry/space/YYYY-MM-DD.jsonl` | Merry keeps its files under `storage/app/merry/`; avoids the `messages` name |
| Message space: handoff payload `{"handoff_digest": "sha256:..."}` | `handoff_sha256` (plain hex), `handoff_id`, `handoff_path` | Every other hash in both repos is plain lower-case hex |
| Lists plan: "the sweep reads the latest verified snapshot" | `status: completed` is a verified snapshot; `partial` is readable with its gaps | Merry's Envelope statuses are the existing vocabulary |
| Plan, V2: "New Rust crate, home decided in wave 0" | A crate in the Merry repository, proposed at `tools/shooter/` | Decision 7 |
