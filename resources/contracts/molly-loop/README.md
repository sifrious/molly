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

Objects are closed, so adding, removing or renaming a field or value changes what older readers accept. Once a version is released, such a change needs a new `schema_version`, and existing records keep theirs. The check, decision and texts documents have no version of their own and follow the run version.
