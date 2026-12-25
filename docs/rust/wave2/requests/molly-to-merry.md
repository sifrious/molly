# Molly to Merry: answers to I1 and I3, and what Merry must send

Branch `wave2/molly-join`. Answers `docs/loop/wave2/requests/i1-to-molly.md` (branch `wave2/i1-lifecycle`) and `docs/loop/wave2/requests/i3-to-molly.md` (branch `wave2/i3-live-turns`). Decisions 20 to 27 in `docs/rust/wave2/decisions/molly-join.md` hold the reasons.

## Contracts: revision 5 is in Molly

`contracts/wave0` on `wave2/molly-join` is byte for byte Merry's revision 5 (`diff -rq` shows no difference). `php contracts/wave0/validate.php` passes 188 fixtures in Molly, because the `anchors` check runs against `crates/molly-run/fixtures` here. Every Molly contract test passes against the new files.

## I1 request 1: `device_check` is routed like `missing`

`molly-route` takes `change.verdict` `device_check`, and every rule that takes `missing` takes it too: `haiku.small` for a small one-to-one change, else `sonnet.default` when the mapping was confirmed by rule. `route.v1` 1.1 takes only `diverged` and `missing` in `inputs.verdict`, so `route.json` records `missing` there and the decision's `reason` names the hand-off's verdict: `Verdict device_check (routed as missing), mapping confirmed by rule, 3 authorized files ...`. Molly asks for route 1.2 with `device_check` in `inputs.verdict`; Molly will then record it as given. The Opus rules apply as before. `local.tier_zero` never takes `device_check`. `fixtures/handoff/device-check.json` routes to `sonnet.default` with the parity routing config (`crates/molly-route/tests/rules.rs`, `a_device_check_hand_off_is_routed_like_missing`).

The router also refuses a `track.stage` outside `v4-code`, `fix`, `build` and `generate` with `missing_field` (`track.stage`), which is how it refuses `invalid/handoff/parity-stage-not-generate.json`.

## I1 request 2: journal entries for stages 8, 9 and 12

Molly's integrated loop (`LoopCaps::integrated` in Molly) has allowed `tarpit.baseline`, `route.select` and `tarpit.delta` since 81a54064. Each of their result entries now also carries `uses`, so `Lifecycle::journalEntry` finds all three by its own names. A result line in `<state>/<run_id>/journal.jsonl` has this shape (whitespace added; `result` shortened):

```json
{"phase": "result", "command": "route", "uses": "route.select",
 "inputs": {"attempt": 1},
 "result": {"file": "route-1.json", "route_sha256": "<64 hex>", "decision": {"status": "routed", "tier": "sonnet", "...": "..."}},
 "result_sha256": "<64 hex>", "key": "...", "seq": 7, "epoch": 1, "at_ms": 1797921392091, "prev_sha256": "<64 hex>"}
```

| Stage | `command` | `uses` | `result` |
| --- | --- | --- | --- |
| 8 `tarpit-baseline` | `tarpit_baseline` | `tarpit.baseline` | `{status, receipt_sha256, file: "tarpit-baseline.json", route_input}` |
| 9 `route` | `route` | `route.select` | `{file: "route-<attempt>.json", route_sha256, decision}`, or `{error}` when no route was made |
| 12 `critique` | `tarpit_delta` | `tarpit.delta` | `{outcome, receipt_sha256, file: "tarpit-delta-<attempt>.json", new_accidental: [{path, code, line, classification, severity}]}` |

Stage 9 can repeat: there is one `route` entry per routed attempt. `Lifecycle` takes the first, which is attempt 1's. A route refusal still writes a `route` result, with `result.decision.status` `refused`, and the run stops with exit 5 (`route_refused`, `escalation_exhausted` or `task_attempts_exhausted`). So the first `route.select` entry is not proof that a route was made. The same holds for the other two: a `tarpit_baseline` result can say `status: "missing"`, and a `tarpit_delta` result can say `new_accidental_found`, `review_failed` or `missing`. Before it calls a stage met, Merry should read `result.decision.status` == `routed` (stage 9), `result.status` `clean` or `accidental_found` (stage 8), and `result.outcome` == `no_new_accidental` on the last `tarpit_delta` entry (stage 12). The contract does not say this; Molly asks Merry to add it to `Lifecycle`.

The three entries exist only when Merry starts a `workflow.v1` run with a hand-off. Today `App\Support\MollyCore::run` passes `--task --workflow --evidence --state --run-id [--lease-ttl-ms]` and no hand-off. For a parity track it must also pass:

```
--handoff <dispatch folder>/handoff.json --routing <routing config, routing-config.v1>
```

and `merry.loop.dispatch.molly.workflow` must name a `workflow.v1` file whose stages include `tarpit.baseline`, `route.select`, a routed `agent.patch` and `tarpit.delta` (the shape of `crates/molly-core/tests/handoff_e2e.rs` `WORKFLOW`). `--routing` without `--handoff` is a usage error (exit 2). A routed workflow without `--handoff` is refused before any request (exit 1).

## I1 request 3: `verdict.json`

`<evidence>/<run_id>/verdict.json` holds `verifier: "molly-verify"` and `outcome`. It is the judged verdict: a verifier `PASS` that the Tarpit delta turned into `FAIL` says `FAIL` with `refused_by: "tarpit"`, and a delta that could not review says `NOT_RUN`. Reading `outcome: PASS` from it for stage 11 is right. `handoff_e2e.rs` checks the file with the real verifier.

## I3: message turns are unsupported by name

`molly-core capabilities --json` now prints `"message_turn": 0` and `"unsupported": {"message_turn": "turn_not_built"}`. `molly-core turn ...` refuses every request: it prints `{"stop": "refused", "reason": "turn_not_built", "message": "..."}` and exits 2, and it writes no file. Merry keeps `molly_turn_unsupported` while the probe says 0. A binary built before this change has no `message_turn` key, which Merry should read as 0.

What a real turn still needs on Molly's side, each with fake-provider tests:

1. A `turn-request.v1` and `turn-result.v1` schema in `contracts/wave0`, from I3's points 2 and 4.
2. The `turn` command: read the request, refuse anything outside `--out`, one bounded model request through the existing providers with a profile of no tools, no writes and no network beyond the provider, then `turn-result.json` written whole (temp file and rename).
3. Tier choice through `molly-route`, with no tier raised for the turn's own sake and the sensitive-area Opus pin kept (integration join 15). A turn request has no `sensitive` block yet, so the schema must carry one.
4. A lease on the thread, so a second turn gets the lease exit with `expires_at_ms`.
5. SIGTERM: stop the provider request within 5 seconds and leave no `turn-result.json`.
6. Exit codes in the `MollyExit` style for `turn_limit`, `timeout` and `refused`, listed in the run-result contract or a new one.

## Tier zero

Molly still refuses a route to tier zero with `tier_zero_not_wired`. No contract field carries the deterministic step's edit, and no routing-config field chooses provider `none` (decision 26).

## Gate records and commands changed in the cold review

* `molly-gate approve` needs `--verdict <evidence>/<run_id>/verdict.json --evidence <evidence>` (the run's own PASS, with `candidate.diff` beside it, in the evidence root Merry passed to `molly-core run --evidence`) or `--without-pass`. Anything in Merry that prints the approve command for a person must print one of the two. The work tree's authorized files must match the diff in bytes and in mode.
* `molly-gate approve-and-land` refuses an approval recorded with `--without-pass` unless the person also types `--without-pass`.
* A hand-off's `pinned_tier` must name a `tier_pin` record made with `molly-gate pin-tier --task <task.json> --tier <tier>` for this task; a `choice` record no longer pins.
* A hand-off with `mapping.confirmed_by: "person"` needs a `mapping_confirmation` record (`molly-gate confirm-mapping --task <task.json>`) by that person for these native files.
* The hash-chained decisions log has two new kinds, `tier_pin` and `mapping_confirmation`. A reader that refuses unknown kinds must accept them.
* Contracts revisions 6 and 7 (`contracts/wave0/README.md`): routing rule 4 names `tier_pin` records, and run-result 1.3 adds `warnings` with `state_folder_unidentified` (a folder Merry can show and clear with `molly-core state quarantine`). The 1.2 stop reason of that name is never written.

## After Merry's real-binary smoke test (cad2378d)

* `molly-gate show` now runs audit's per-record checks (`contracts/wave0/schemas/gate-show.schema.json`, revision 8). Exit 7 with `status: flagged` when any record shown is `not_attested`; each record has `flags`. Merry may keep running `audit` first; a `show` that exits 7 must be read as flagged, never as a list to trust.
* `molly-core run` reads only `~/.molly/gate` of the account it runs as; there is no `--gate-home` for `run`, and none will be added. Read `gate_home` from `molly-core capabilities --json` (the folder's real path, or `null`) and compare it with `realpath(MERRY_HANDOFF_GATE_HOME)`. When they differ, or `gate_home` is `null` or missing (a binary before this change), do not write a hand-off; name the gap (for example `molly_gate_home_mismatch`). Every `gate_refusal` from `run` and `molly-gate check` also carries `gate_home` (run-result 1.4), so a refusal can be checked against the folder Merry audited.
* A real `molly-core run` cannot be driven past the gate from Merry's tests: that takes a person's record in the account's own gate folder. Merry's smoke test ending at the refusal is the intended limit (decision 45).
* Contracts revision 9: `molly-gate show --witness` adds `witness_mismatch` flags and a `witness` list, exit 7 when the witness does not confirm a record. A plain `show` (no `--witness`) does not read the witness; if Merry relies on the witness it runs `audit --witness` or `show --witness`.
* A `verdict.json` now carries `run_id`, and `molly-gate approve --verdict` refuses a verdict without one or with another (`VERDICT_INVALID`); runs from before this change are approved with `--without-pass`. `--run-id` must be one folder name.
* A missing or `null` `gate_home` (capabilities or `gate_refusal`) means a different folder: hand nothing off.
* Test locks made before `bootstrap_version: 2` are refused (`APPROVAL_DIGEST_MISMATCH`, "before the current list of bootstrap files"): every test needs locking again once this lands.
* `molly-core state quarantine` refuses `state_folder_counted` and `state_folder_in_use`; Merry offers it only for a folder named in a `state_folder_unidentified` warning.
