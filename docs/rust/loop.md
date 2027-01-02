# The loop records and the facilitator

Architecture decision: every ticket moves only through one command bus, from the initial prompt to Done, and the steps stay decoupled. See [A command bus from the initial prompt to the completed ticket](../decisions/2026-12-30-command-bus-from-prompt-to-completed-ticket.md).

`crates/molly-loop` holds the records of one change on its way from an incoming signal to a recorded result, and the program that decides which step runs next. That program is called the facilitator. The crate also builds the `molly-loop` command, for callers that are not written in Rust. `molly-core loop` has the same commands, for a caller that runs only that program.

The crate calls no model, opens no file and reads no clock. It runs no test, takes no screenshot and publishes nothing. The caller does that work, passes the records in, and gets an answer. The same input always gives the same answer.

```bash
cargo run -q -p molly-loop -- change < arrival.json
cargo run -q -p molly-loop -- next < run.json
molly-core loop check < record.json
```

## The change record

A change record (`loop-change.v1`) keeps one incoming signal word for word. Later steps quote the signal itself, so no summary replaces it.

| Field | What it holds |
| --- | --- |
| `source` | `merge_request`, `telegram`, `sentry`, `mixpanel`, `prompt`, `review`, `follow_up` or `other` |
| `source_id` | The ID that the source gives the item |
| `occurred_at` | When it happened at the source |
| `signal`, `signal_sha256` | The original text and its SHA-256 |
| `provenance` | `recorded_by` and `recorded_at`, and optionally `command_id` and `locator` |
| `parent` | The parent's change ID and the `depth`. A `follow_up` must have one, and no other source may. |
| `id` | A digest of `source`, `source_id` and `signal_sha256` |

Two arrivals with the same source, source ID and signal get the same `id`, whatever their times and provenance are. `Changes::add` keeps the first record and returns `false` for a repeat. A stored record whose digest or ID does not match its contents is refused when it loads.

Use `review` for another person's pull or merge request. In such a run the fix must have `"delivery": "proposal"`, and a draft of kind `push` is refused, so their branch is not changed.

## The triage record

A triage record (`loop-triage.v1`) restates one problem: the `actor`, an optional `variant`, the `motion` (what the actor does), the `condition`, the `expected` and `observed` results, the `location`, the `authority` behind the expected result, the `impact`, the `history` and the `open_questions`. A change with two problems gets two records.

Most of these fields are claims, and each claim has a grade:

| Grade | Needs | Can support another claim |
| --- | --- | --- |
| `observed` | Text and at least one citation that holds | Yes |
| `inferred` | Text and at least one citation that holds | Yes |
| `assumed` | Text | No |
| `unknown` | A reason | No |

A claim that is left out loads as `unknown` with the reason `not given`.

A citation has one of two kinds. `signal` quotes words of this run's change record, exactly. `text` pins a repository text by `path`, `symbol`, full `commit` and `sha256`. The caller supplies the current digest of each cited text in `texts`:

- `texts.base` holds the texts on the base branch.
- `texts.fixed` holds them with this run's change. The steps from `system_check` on look there first.

A citation is stale when the current digest differs, or when `sha256` is `null` because the text is gone. It is unchecked when `texts` does not list the path and symbol. Neither counts as support.

The `authority` is a `person`, a `ticket`, a `rule` or a `story`. Without one, the expectation is only proposed and the `hypothesis` step is refused. A `rule` that cites the same file as the `location` is refused, because code is not the authority for its own behavior.

### The desk form

`molly-loop triage` also takes a desk record (`loop-desk-triage.v1`), which states one change as a decision for a person:

| Field | What it holds |
| --- | --- |
| `answer`, `choice` | The suggested answer, and the offered choice it picks. `choice` is `null` when none fits. |
| `why`, `sources` | Each fact behind the answer, and where the facts were read |
| `next` | What happens next |
| `group` | `clear`, `judgment`, `stale` or `waiting` |

The `schema_version` says which form a record has. The desk form has no actor, condition or authority, and its facts have no grade. The `hypothesis` step therefore takes the first form only.

## The steps

The steps have three groups: identify (`hypothesis`, `evidence`, `statement`), act (`inventory` to `publish`) and maintain (`monitor`, `compare`, `follow_up`). A refusal lists every missing field at once. The table names the main causes.

| Step | Hands over | Refused when |
| --- | --- | --- |
| `hypothesis` | The triage, the motive, the environment, and the searches for earlier and overlapping work | A main claim is unknown, no authority is named, or nobody looked for history or overlap |
| `evidence` | An outcome: `reproduced`, `not_reproduced`, `expectation_wrong` or `already_exists`, with its proof | The reproduction never failed or failed for another reason, the control did not pass every time, or the conditions or captures are incomplete |
| `statement` | The problem in one reading, the user stories, the plan with its complexity review, and optionally the seams that the tests are written from | A claim is assumed or uncited, a claim contains the word "or", there is no story, a listed seam has no name or documentation, or a complexity check did not run or found an accidental part |
| `inventory` | One locked test per story, failing or marked `already_works`, with its captures | A story has no test, a test fails for another reason than the stated one, or a story with `on_screen` has no screenshot |
| `fix` | The diff, the files, and the same tests passing | The diff and the listed files differ, a file is outside the plan, a locked test was edited or replaced, a test passes fewer times than it ran before, or a capture has no counterpart |
| `system_check` | `holds`, `clash` or `unknown` for each system that the plan names | It names another fix, a system was not looked at, or a result has no support |
| `plan_comparison` | The plan beside the results, and a fix for each clash | A clash has no fix, a difference is not accepted, or the locked tests did not run again after a clash was fixed |
| `drafts` | Each piece of documentation or communication, with its location and digest | A location is not permanent, such as a path with a `tmp` or `.claude` folder. A text with no address yet names the application and row that keep it, as `record`. |
| `publish` | An approval and a receipt for each draft | A person has not approved a draft that others will see, there is neither a receipt nor a person who publishes it (`handed_to`), or what went out is not the draft |
| `monitor` | The crawls, the targets and the release watch | A crawl runs less often than every 30 minutes, the newest one did not reach every target, or a page changed and nobody checked its tracking or, on the web, whether mobile needs it |
| `compare` | The finished change beside the plan | It adds more lines or names than planned with no accepted difference |
| `follow_up` | The receipts, decisions, insights and work for new runs | There is no decision, an insight has no evidence or usable link, or something the monitor flagged has no work item |

A failing item in `inventory` is the expected result of that step. The problem was reproduced, so at least one story has to fail. When none does, the inventory is refused.

## The journal

A run (`loop-run.v1`) is a change record and a list of entries. The `about` field of a message names the digest of a current record, as `molly-loop digest` prints it. `blocked` and `not_needed` can also name the change ID.

| Entry | What it does |
| --- | --- |
| `handoff` | Adds the record of a step. An incomplete record is kept in the journal, and the facilitator refuses it. |
| `need_context` | Sends an earlier record back with the paths, symbols or rules that are missing. |
| `challenge` | Sends an earlier record back with a reason and at least one citation. |
| `blocked` | Asks a question that a person must answer before the run goes on. |
| `not_needed` | Skips a step with a reason. Only `drafts`, `publish`, `monitor` and `compare` can be skipped. |
| `stopped` | Ends a step without a record: `crashed`, `out_of_budget` or `no_progress`, with what is known. |
| `answer` | Answers an open question. Only a person can. When the plan depends on the question, the statement is handed over again with the answer in view. |
| `close` | Ends the run with a reason. Only a person can. |

A changed or returned record puts every later record out of date, and those steps run again. Handing back the same record that was sent back stops the step with `no_progress`.

## How the facilitator decides

`next` first looks at whether a person closed the run, then at unanswered `blocked` questions. After that it goes through the steps in order and stops at the first one that is not finished. It answers with one action:

| Action | Meaning |
| --- | --- |
| `run` | Run this step, with the reason: `in_order`, `refused`, `returned`, `not_reproduced`, `accidental_parts` or `nothing_to_fix`. |
| `ask_person` | Only a person can move the run: a question is open, or everything missing needs a person. |
| `stopped` | The step gave up. A new record of the step starts it again. |
| `finished` | The run ended as `fixed`, `not_fixed` (the release watch saw the original signal again), `expectation_wrong`, `already_exists` or `closed_by_person`. |

`may_act` is true only when the run is not closed, no `blocked` question is open, and `hypothesis`, `evidence` and `statement` are complete with no open question that affects the plan. Check it before you change code.

An approval, an answer or a used-up budget cannot pass a failed early step. The facilitator checks the records again on each call and reaches the failed step before it looks at any later entry. These three steps cannot be skipped, and `stopped` makes the action `stopped`, so it does not move the run on.

## The commands

Each command reads one JSON document from standard input and prints one line of JSON.

| Command | Input | Prints |
| --- | --- | --- |
| `change` | An arrival: a change record without `schema_version`, `id` and `signal_sha256` | The change record |
| `start` | A change record | An empty run |
| `add` | `{run, entry}` | The run with the entry |
| `check` | `{run, record, texts}` | Whether the record is complete, and what the run does with it |
| `next` | `{run, texts}` | `next`, `may_act` and `open_questions` |
| `triage` | `{change, triage, texts}` | What the triage record lacks, as `missing`. It takes either form. |
| `digest` | A step record, with its `step` field | The digest that `about` cites |
| `flags` | A monitor record, without a `step` field | What a person should look at after the newest crawl |
| `open` | `{parent, follow_up, open, provenance, limits}`, with `follow_up` without a `step` field | The runs to open, already open, or held for a person |

The exit code is 0 for an answer, 1 for a refused document and 2 for a usage error. A refused document prints `{"status":"refused","error":"..."}`. A step record that lacks something is an answer, so `check`, `next` and `triage` exit 0 and list what is missing.

`add`, `check`, `next`, `digest` and `molly-core run --loop` check every step record in the document against the schema of its step before they use it. A misspelled field, a wrong type or an unknown value is refused, with its path in the document and the nearest field name:

```json
{
  "status": "refused",
  "error": "record.plan.fils: unknown field `fils`, did you mean `files`?",
  "fields": [
    {
      "path": "record.plan.fils",
      "kind": "unknown_field",
      "message": "unknown field `fils`",
      "suggestion": "files",
      "allowed_values": ["id", "change", "files"]
    }
  ]
}
```

`allowed_values` is shortened here. `error` names every refused field, separated by `; `, and `fields` is there only when a step record has wrong fields. The [contract README](../../resources/contracts/molly-loop/README.md#step-documents) lists the kinds. A record may have the form `{"step": ..., "schema_version": 1, "record": {...}}` or the form without a version. Both get the same answer and the same digest, and a run keeps the form without a version.

`check` adds the record to a copy of the run and stores nothing. It prints everything `next` prints, and also `step`, the record's `sha256`, `accepted` and `missing`. `accepted` is about this record alone. When an earlier step is unfinished, `next` names that step, so go on only when `accepted` is `true` and `next` is not an earlier step.

`molly-core capabilities --json` prints `"loop_records": 1` when `molly-core loop` answers these commands. An older `molly-core` exits 2.

## Start a run from the loop

For task-bound custom profiles, protected test evidence, and the release handoff,
see [Private workflows and evidence handoffs](private-workflows.md).

`molly-core run --loop <file>` asks the facilitator before it does anything else. The file is the `{run, texts}` document that `next` reads. No one has to be at the keyboard: the run starts, or it exits 7 and prints why it did not.

```bash
molly-core run --loop loop.json --task task.json --workflow workflow.yaml --evidence evidence --run-id queue-reply-1
```

The run starts when all of these hold:

- The next action is to run `fix`. So `hypothesis`, `evidence`, `statement` and `inventory` are complete, and no question that the plan depends on is open. A fix that was sent back, or that broke the case that worked before, can start again.
- Each file in the task's `authorized_files` is in the plan.
- The task's `required_tests` name the test of each failing story. The test of a story that already works only has to be in `protected`: it never failed, so a person cannot lock it. Each test still has the digest that the inventory locked. Molly reads the test from the task's repository, at its `revision` when it has one.

Otherwise the exit code is 7 and no model is asked. The document has everything `next` prints, and also:

| Field | What it holds |
| --- | --- |
| `code` | Why it did not start. See the next table. |
| `needs_person` | `true` when only a person can go on |
| `problems` | Each question, missing field or difference, one to an entry |
| `message` | The same in one sentence |

| `code` | Meaning |
| --- | --- |
| `needs_person` | A question is open, or everything missing needs a person. |
| `step_unfinished` | `next` names an earlier step to run first. |
| `step_stopped` | A step gave up. |
| `fix_needs_evidence` | The change is there. Only its captures or repeated runs are missing, and the caller adds those. |
| `fix_done` | `next` names a later step. |
| `loop_finished` | The loop ended, for example because a person closed it. |
| `task_outside_loop` | The task leaves the plan, or a locked test changed. |
| `other_run` | This `--run-id` worked from another task, plan or test. Use a new one. |

```json
{
  "error": "loop_not_ready",
  "code": "needs_person",
  "message": "Molly did not start: Which reply do agents expect?",
  "needs_person": true,
  "problems": ["Which reply do agents expect?"]
}
```

Except for `other_run`, a refusal makes no folder, so the same `--run-id` can start later. Once the run has copied the repository, it checks the locked tests again in its copy and writes the digests of the plan and the inventory in its journal. A killed run goes on, and a finished one repeats its answer, only for the same task, plan and tests.

A finished run writes `loop-result.json` to its evidence folder. Its `entry` is ready for `molly-core loop add`:

- After `PASS`, it hands over a `fix` record with the diff, the files and one passing run for each story whose test the task requires, because the verifier confirmed that the tests in each of those files ran and passed. `missing` lists what the caller still has to add: the captures from after the change, the runs of the case that worked before, the runs of each story that already worked, and more runs when a test ran more than once before the change.
- After any other verdict, it is a `stopped` entry with the verdict, the number of attempts and the reasons. The cause is `out_of_budget` for a budget stop and `no_progress` otherwise. Add it when nobody will try again. While the loop has this entry, a new run exits 7 with `step_stopped`.
- When a secret in the patch was masked in the evidence, the entry is `stopped` after a `PASS` too, because the masked patch must not be applied.

When `loop-result.json` cannot be written, the verdict and the exit code stand, and standard error says why.

A run that waits for consent has no `loop-result.json` yet. Standard output and the other exit codes stay the same. A run with `--handoff` still needs a person's test lock on record. Without `--loop`, `molly-core run` does not ask the facilitator.

`molly-core capabilities --json` prints `"loop_run": 1` when `run` takes `--loop`. An older `molly-core` exits 2. The exit code 7 and both documents are described here and in `resources/contracts/molly-loop`, not in `contracts/wave0/exit-codes.json`.

## Example: the queue reply

The signal is "An agent asks to start a task that is already queued and is told queued: true." The complete run is in `crates/molly-loop/tests/fixtures/queue-reply.json`. The outputs below come from that file, shortened to its first entries and formatted here for reading.

With no entries, `next` prints:

```json
{
  "change": "062ffd353c0d57c76bb6679a866f40101e9c6460198aed2925fd36300523e422",
  "next": {"action": "run", "step": "hypothesis", "reason": {"why": "in_order"}},
  "may_act": false,
  "open_questions": []
}
```

With the first three records, `next` is `{"action":"run","step":"inventory","reason":{"why":"in_order"}}` and `may_act` is `true`. The open question about the web pages has `"affects_plan": false`, so it is listed and does not stop the run.

Remove `condition` from the statement, and `next` refuses it by name (`open_questions` left out):

```json
{
  "change": "062ffd353c0d57c76bb6679a866f40101e9c6460198aed2925fd36300523e422",
  "next": {
    "action": "run",
    "step": "statement",
    "reason": {
      "why": "refused",
      "by": "inventory",
      "missing": [{"field": "condition", "why": "unknown: not given", "needs_person": false}]
    }
  },
  "may_act": false
}
```

The answer is the same when all later records and approvals are in the journal. With an assumed condition, `why` is `assumed, and an assumption supports nothing`. When the same incomplete statement is handed over again, the step stops:

```json
{"action": "stopped", "step": "statement", "cause": "no_progress", "known": "still missing: condition"}
```

An attempt to skip the statement with `add` exits 1:

```json
{"status":"refused","error":"statement may not be skipped"}
```

The complete run prints `{"action":"finished","ending":"fixed"}`. Its follow-up record leaves work for the web pages, and `open` makes a change record for it with the source ID `should_fix:web pages` and `depth` 1.

## Modules you can use alone

The step records use some of these modules. No step uses `actors`, `expectations`, `absence_search` or `chunk`: the caller calls them. None has a command.

| Module | What it does |
| --- | --- |
| `actors` | Keeps the list of roles and their variants, and finds entries without a story, a create command or current evidence. |
| `expectations` | Links expectations, stories and tests, works out whether an expectation is supported, and lists what needs a recheck. |
| `absence_search` | Searches supplied texts and closed lists, with a control that the same search must find. |
| `chunk` | Holds one unit of code, documentation, ticket, trace or story at three sizes, splits long units and compares two readings. |
| `watch` | Counts the original signal and the fix-worked signal after a release. Two zero counts read as `not_seen_yet`. |
| `insight` | Saves short lessons with evidence, and finds them by code or by the words of a situation. |
| `repeat` | Counts repeated runs, and finds the facts that turn a problem on or off. |
| `manifest` | Describes captures and their environment, and pairs the captures of two runs. |
| `plan_review` | Holds the seven complexity checks and the labels `essential`, `pragmatic` and `accidental`. |

## Schemas

The JSON Schemas are in `resources/contracts/molly-loop/`: change, triage, desk-triage, run, check, decision, texts, run-refusal and run-result. The crate does not read them when it runs.

`resources/contracts/molly-loop/steps/` holds the input and output document of each step, generated from the types in `crates/molly-loop/src/handoff`. `handoff::read` checks a document against the schema of its type and lists every refused field with its path, a kind such as `unknown_field` or `invalid_variant`, a suggested field name, and the accepted values. `handoff::format_repair_prompt` turns that list into a prompt for a model, and `handoff::read_step_record` reads a saved record without a version as version 1. `src/Loop/Handoff` in PHP reads the same documents with the same errors. The [contract README](../../resources/contracts/molly-loop/README.md#step-documents) lists the files and the error kinds.

## Limits

- `molly-core run --loop` carries out only `fix`. The caller runs the other steps, stores the run and schedules the crawls.
- The caller vouches for who is a person. The crate sees only `"kind": "person"` and a name.
- The caller supplies the current text digests. The crate does not read repository state, so it cannot tell that a commit, file, diff or test result is real.
- By default, follow-ups go 3 runs deep and one record opens at most 10 runs. Both numbers are choices, and `limits` changes them for one `open` call. Work past a limit is held for a person.
- `open` finds duplicates only among the change records in `open` and the work in the same record, by kind and subject.
- The signal is kept word for word and is not redacted. Keep secrets out of it, or mask them before you log a record.
- The caller keeps the budget. The facilitator notices when a step hands over the same record twice, and does not count rounds with different records. Send `stopped` with `out_of_budget` to end them.
- A run whose change was released waits in `monitor` only as long as the caller waits to hand over the record. The crate schedules no crawl.

### Private ordered checkpoints

A local caller can add `private_protocol` to its existing `run --loop` document. Keep that
document and its evidence off Git. The generic schema does not ship a private profile. Set
`private_protocol.run_stage` to the writer stage and `private_protocol.checkpoint` to a
`molly.private-protocol/1` value. The checkpoint names the versioned local profile, Git base
and exact task-file SHA-256. Each stage declares its required output names. Prior completed
receipts form an uninterrupted prefix (starting at 1); each binds its profile, task, base,
the previous receipt digest and one digested JSON value per required output. Use
`PrivateProtocol::record_next` to build records and `require_next` before executing a stage.

The writer cannot start before stage 3's evidence has been recorded, and cannot jump past
any later unrecorded prerequisite. Legacy loop decisions, locked-test checks and write
authorization still apply. The existing run journal binds only the checkpoint digest;
resuming under the same run ID with no checkpoint or a different one is refused. Preserve
the original file for that run; append later-stage results to a separate continuation
checkpoint. The exit-7 `private_protocol_not_ready` response contains a refusal code, never
profile text or evidence. A valid checkpoint checks stored claims and identity; it does not
by itself certify how an external stage produced its output.

The private test plan may declare the `seatbelt-offline-sqlite/1` bootstrap profile for
one exact protected PHPUnit file. This is not an arbitrary environment override. Molly
checks the pinned configuration and bootstrap files, keeps the network sandbox, and
asks the independent verifier to reproduce the exact expected assertion before inference.
Only a contained local PostgreSQL reachability finding can be replaced, after the actual
run reports Seatbelt denial and the frozen in-memory SQLite fallback. An unsafe database
host, mismatched lock or other preflight blocker is not waived.
