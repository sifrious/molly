# molly-loop contracts

JSON Schema draft 2020-12 for the documents that `molly-loop` and `molly-core run --loop` read and print. The Rust types in `crates/molly-loop/src` are the source of truth, and `crates/molly-loop/tests/schemas.rs` compares the two.

| File | Document | Written by |
| --- | --- | --- |
| `change.schema.json` | One incoming change, `loop-change.v1` | `molly-loop change` |
| `triage.schema.json` | One problem in a change, `loop-triage.v1` | The caller, as part of the hypothesis record |
| `run.schema.json` | A change and its journal, `loop-run.v1` | `molly-loop start` and `molly-loop add` |
| `desk-triage.schema.json` | The other form of a triage record, `loop-desk-triage.v1` | The caller, as input to `molly-loop triage` |
| `check.schema.json` | Whether one step record is complete, and the next action | `molly-loop check` |
| `decision.schema.json` | The next action | `molly-loop next` |
| `run-refusal.schema.json` | Why the loop did not let a run start | `molly-core run --loop`, exit 7 |
| `run-result.schema.json` | The entry that a finished run leaves for the loop, `loop-result.v1` | `molly-core run --loop`, as `loop-result.json` in the evidence folder |
| `texts.schema.json` | The digests that cited texts have now | The caller, as input to `check`, `next` and `triage` |

Each file is complete on its own, so types that several files use are repeated under `$defs`. Objects accept no unknown field.

A run accepts a step record with missing fields, because `molly-loop next` names each missing field. A valid document can therefore still be refused.

## Versions

Objects are closed, so adding, removing or renaming a field or value changes what older readers accept. Once a version is released, such a change needs a new `schema_version`, and existing records keep theirs. The check, decision and texts documents have no version of their own and follow the run version. The step documents below use an integer `schema_version`, now `1`.

## Step documents

`steps/` holds the documents that the twelve steps hand to each other. `crates/molly-loop/src/handoff` defines them, and `crates/molly-loop/tests/dto_schema_drift.rs` fails when a file differs from what the Rust types generate. After changing a step record, write the files again:

```bash
MOLLY_WRITE_SCHEMAS=1 cargo test -p molly-loop --test dto_schema_drift
```

| File | Document |
| --- | --- |
| `<step>.output.schema.json` | What a step hands on: `{"schema_version": 1, "record": {...}}` |
| `<step>.input.schema.json` | What a step receives: `schema_version`, the change record, and the earlier records that its check reads or that the step writes about. `follow_up` receives all of them. Every input also takes an optional `group_context`, where the supervisor of a group adds guidance and fields copied from earlier records. |
| `output.schema.json`, `input.schema.json` | The same documents for any step, with a `step` tag first |

The same command rewrites `crates/molly-loop/tests/fixtures/handoff-example.json`, the outputs and inputs of the example run as Rust prints them.

`src/Loop/Handoff` mirrors every type as a PHP readonly class or backed enum. `StepHandoff::output()`, `StepHandoff::input()` and the `fromArray()` of each class check a document against these files and throw `HandoffRejected` with every refused field. `tests/Unit/Loop/StepDtoParityTest.php` compares the classes with the files, and `crates/molly-loop/tests/fixtures/handoff-refusals.json` holds refusal cases that Rust and PHP must answer with the same errors.

A refused field has a path, such as `record.plan.review.checks_run[0]`, a message, and one of these kinds:

| Kind | Meaning | `allowed_values` |
| --- | --- | --- |
| `unknown_field` | The object has no field with this name | The fields of the object |
| `invalid_type` | The value has another JSON type, such as `null` where text is needed | The values of the enum, when one is expected |
| `missing_field` | A field without a default is not there | The tags, for the tag of a tagged object |
| `invalid_variant` | The text is not a value of the enum or a tag of the object | The accepted values |
| `unsupported_version` | This build does not read the `schema_version` | The version that it reads |
| `invalid_value` | The type is right and the value is not, such as a negative count | None |

For an unknown field, `suggestion` names the field with the nearest name when the edit distance is at most a third of that name's length (at least 2), or when one name contains the other and the shorter has four or more characters. `format_repair_prompt` in Rust and `RepairPrompt::format()` in PHP turn the errors into the same prompt for a model, one line for each field. A `schema_version` that the build does not read is then the only error, because a document of another version follows other rules.

### Results of the Tarpit check and the verifier

The Tarpit check and the verifier are not steps, and their results are not entries of a run. They have the same envelope, `{"schema_version": 1, "record": {...}}`, with schemas in `results/`:

| File | Document | Made by |
| --- | --- | --- |
| `tarpit.schema.json` | The findings of a complexity review, with the severity of the worst one as `blocking`, `warning` or `none` | `Review::to_handoff` in `molly-tarpit` |
| `verification.schema.json` | The verdict about a change, with the checks and commands behind it | `VerificationOutput::from_verdict` in `molly-loop` |

`TarpitOutput` and `VerificationOutput` in `src/Loop/Handoff` read and print them in PHP. Nothing writes these documents during a run yet. `verdict.json` keeps its form, without an envelope.

### Saved records of version 0

A run journal keeps each step record without a version: `{"step": "fix", ...fields}`. `upgrade_step_record` and `StepHandoff::upgradeRecord()` move such a record to version 1, `{"step": "fix", "schema_version": 1, "record": {...fields}}`. `read_step_record` and `StepHandoff::readRecord()` read a record of either version. A higher version, such as one from a newer build, is refused with `unsupported_version`.

`molly-loop` and `molly-core run --loop` read the records of a run in either form, and print and digest them without a version.

### Limits of the PHP check

- PHP decodes `{}` and `[]` to the same empty array, so the PHP check takes an empty array where an object is expected. Rust refuses `[]` there.
- PHP checks the fields of a change record. Rust also checks that `signal_sha256` is the digest of the signal and that `id` follows from the source, source ID and digest, and refuses a mismatch with `invalid_value`.
- PHP reads an integer above `PHP_INT_MAX` as a float, so it refuses a `u64` count that large as `invalid_type`.
