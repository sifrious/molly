# Single-dispatch workflows

A task with a `workflow` section is one dispatch of Burdgen's `molly.atomic-workflow.v1` (MME-9861). One `molly-core run` takes it through six stages under one run id: RED on the original source, a frozen contract, approval at a boundary, a bounded implementation, an independent GREEN, and a receipt that binds every stage. A human boundary stops the run after the contract is frozen until `--consent` approves exactly that contract.

The task is an [atomic task](atomic-tasks.md) whatever its workflow file says, so the context record, the test lock, the apply and the recovery rules of an atomic task apply too.

## The task section

Burdgen writes the section with `MollyWorkflowContract::taskSection()`:

```json
"revision": "<verification revision>",
"required_tests": ["tests/Unit/EmailValidatorTest.php"],
"workflow": {
  "id": "wf-email-validator-1",
  "mode": "red-to-green",
  "contract_sha256": "<64 hex>",
  "source_revision": "<original source revision>",
  "stages": ["red", "freeze", "approve", "implement", "green", "receipt"],
  "approval_boundary": "human",
  "protected_tests": [{"path": "tests/Unit/EmailValidatorTest.php", "sha256": "<64 hex>"}],
  "red": {"expect": "fail", "required_tests": ["tests/Unit/EmailValidatorTest.php"]}
}
```

`revision` is the verification revision: the original source with the protected tests. `source_revision` is the original source. Before the first process freezes the base, `molly-core run` compares the two commits in the task's repository and refuses a verification revision that changes a file outside `protected`, because RED has to run against the original source. Like any task that cannot run, the refusal goes to stderr with exit 1, and nothing is frozen.

`molly-core run` refuses a section that breaks one of these rules, before anything starts:

- `id` is 8 to 128 lowercase letters, digits, dots, colons, dashes or underscores.
- `mode` is `red-to-green`, and `stages` lists the six stages in that order.
- `contract_sha256` is 64 lowercase hex characters. Molly binds the digest and never computes it.
- `source_revision` and `revision` are full commit ids.
- `approval_boundary` is `human` or `fixture`.
- Each pinned test is covered by `protected`, run by `required_tests`, named once, and has a 64-character digest.
- `red.required_tests` is the task's `required_tests`, and `red.expect` is `fail`.
- The task has no `test_contract`. The approve stage approves the pinned tests instead.
- Unknown fields are refused. Consent is never part of the task.

Without `--run-id`, the run id is `wf-` and 32 hex characters of the digest of the workflow id and the contract digest, so the same dispatch always reaches the same run. With `--run-id`, a run whose `started` entry names another workflow or contract is refused as `stale_attempt`.

## Consent

Consent arrives as `--consent <file>`, in the shape of `MollyWorkflowContract::consentDocument()`:

```json
{"approval_ref": "burdgen:workflow-consent:7", "boundary": "human", "contract_sha256": "<64 hex>",
 "granted_at": "2026-12-24T09:00:00Z", "granted_by": "reviewer:42", "workflow_id": "wf-email-validator-1"}
```

The file is read and checked before the run is found, its lease taken or its journal opened, so a refused consent changes nothing. `molly-core run` prints `{"error": "<code>", "message": "..."}` and exits 2:

| Code | When |
| --- | --- |
| `consent_mismatch` | The consent names another `contract_sha256` or another `workflow_id`. |
| `consent_invalid` | The file cannot be read or has other fields, `approval_ref`, `granted_by` or `granted_at` is empty or longer than 200 bytes, `state` is there and not `granted`, `boundary` is not `human`, the task approves at a `fixture` boundary, or the task has no `workflow` section. |

A `fixture` boundary approves itself and takes no consent.

## The stages

The journal records the stages that Burdgen checks, in this order. Each record entry carries the record and `record_sha256`, the SHA-256 of the record's bytes as the bundle writes them, and the journal refuses an entry whose record does not match its digest.

| Entry | What it records |
| --- | --- |
| `red_proven` or `red_not_proven` | `workflow/red.json` and, when RED is not proven, its problems. |
| `test_locked` | The test lock, with the pinned tests as the approved files and `workflow_id`. |
| `contract_frozen` | `workflow/contract.json`, bound to the RED record by `red_sha256`. |
| `awaiting_approval` | A human boundary without consent. Written once by each process that stops there. |
| `approved` | `workflow/approval.json`, bound to the frozen contract by `contract_frozen_sha256`, and who granted the consent and when. |
| `implementation_started` | Nothing is implemented, and the model is not asked or warmed up, before this entry. |
| `model_request` and `model_response` | Every model request, with one `request_id`. The request is written before the model is asked, and the response once the answer is in the journal. |
| `green_verified` or `green_failed` | The GREEN outcome and the SHA-256 of `verdict.json`. |
| `receipt_written` | The SHA-256 of `workflow/receipt.json`. |

`workflow/red.json` lists each pinned test with the SHA-256 of its bytes at the verification revision, read from Git by the run, and the cases that the independent verifier reported for it. Each case has `name`, `status`, `failure_class`, `message` and `duration_ms`. The command has `cmd`, `exit_code`, and `started_at` and `finished_at` in RFC 3339 UTC with milliseconds, as the verifier recorded them.

RED is proven by the rule that Burdgen applies to the same record (`MollyRedRecord`): every pinned test has the pinned bytes and the result `failed`, each of its cases failed with a failure class, and the RED command exited 1 to 255 between two RFC 3339 UTC times. Otherwise the run ends with the verdict `RED_NOT_PROVEN`, exit 3, before the contract is frozen and before the model is asked. Its blockers start with `red_not_proven`, `test_bytes_mismatch` or `red_record_invalid`. A RED in which nothing ran ends with `NOT_RUN` and `red_not_run`, as for any atomic task.

## Exit codes and the summary

| Exit | Verdict | Meaning |
| --- | --- | --- |
| 0 | `PASS` | GREEN passed and the receipt binds every stage. |
| 1 | `FAIL` | GREEN failed. The receipt is written with `outcome: FAIL`. |
| 2 | | The consent was refused. Nothing changed. |
| 3 | `AWAITING_APPROVAL` | The run waits at its human boundary. It is not concluded. |
| 3 | `RED_NOT_PROVEN` | RED did not prove meaningful RED. The run is concluded. |
| 3 | `NOT_RUN`, `REVIEW_REQUIRED` | As for any run. |
| 4 | | Another process holds the run's lease. |

The summary on stdout has the fields of any `molly-core run` and `workflow_id`. A waiting run's bundle has `task.json`, `workflow.yaml`, `workflow/red.json`, `workflow/contract.json` and a `verdict.json` with `AWAITING_APPROVAL`, listed in `bundle.sha256`. `molly-core show` and the dashboard give such a run the status `awaiting_approval`.

## Resume and replay

The same run id with `--consent` resumes a waiting run after its frozen contract: RED does not run again and the contract is not frozen again. A process that dies later resumes after its last journaled stage, as any atomic task does. An approval is durable, so a later process does not need consent again.

A process that dies after the model's answer is in the journal and before `model_response` leaves a response owed. The next process writes it and asks the model nothing. A process that dies after `model_request` and before the answer leaves the request open: the next process records the request as `interrupted` and asks again under a new `request_id`, and the open request stays in the journal for Burdgen to decide on.

A concluded dispatch is replayed: the summary comes from the journal with `replayed: true`, and nothing runs.

## Evidence

The bundle of a concluded dispatch adds `workflow/red.json`, `workflow/contract.json`, `workflow/approval.json` and `workflow/receipt.json` to the files of an atomic task. The receipt (`molly.workflow-receipt.v1`) names the workflow, the Molly run, the task, the contract digest, both revisions, the SHA-256 of `candidate.diff`, the authorized files that the diff changes, the SHA-256 of each stage record and of `verdict.json`, and the outcome. It is written only once the implementation started.

The flow is tested end to end with the `cli-option` fixture in `crates/molly-core/tests/workflow_dispatch.rs`, and the decisions from the task, the consent and the journal alone in `crates/molly-run/tests/workflow_dispatch.rs`.

## Limitations

- RED reads Rust cases from the output of `cargo test`. A Rust case has `failure_class: "panic"`, the first line of its panic message when the output has it, and no duration.
- RED reads PHP cases from the JUnit report of Pest or PHPUnit, and finds the file of each case through the class list of the frozen base. A PHP case has the class that was thrown and its duration, and no message.
- `assertions_failed` is not in the RED record. Neither Pest's report nor `cargo test` gives it per file.
- Molly does not compute `contract_sha256`. It needs the GREEN agreement that only Burdgen has.
- The receipt's `changed_paths` are the authorized files that the concluded diff changes, in the order of `authorized_files`.
