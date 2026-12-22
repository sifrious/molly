# `molly-core run` exit codes Merry reads

The machine-readable copy is [exit-codes.json](exit-codes.json); stdout shapes are [schemas/run-result.schema.json](schemas/run-result.schema.json). Existing codes are read from Molly 703ad8e0: `crates/molly-core/src/main.rs` (`main`, `run_task`), `crates/molly-verify/src/outcome.rs` `Outcome::exit_code`, `crates/molly-run/src/durable.rs` `LeaseError::code`.

| Code | Status | stdout | Verdict | Merry `result.json` | Merry gap |
| --- | --- | --- | --- | --- | --- |
| 0 | existing | run summary | `PASS` | `met` | none |
| 1 | existing | run summary | `FAIL` | `blocked` | `molly_fail` |
| 1 | existing | **nothing** (message on stderr) | none | `blocked` | `molly_error` |
| 2 | existing | nothing (message and usage on stderr) | none | `blocked` | `molly_usage` |
| 3 | existing | run summary | `NOT_RUN` or `REVIEW_REQUIRED` | `blocked` | `molly_not_run:<first blocker>` or `molly_review_required` |
| 4 | existing | lease document `{error, message, holder?, expires_at_ms?}` | none | `blocked` | `molly_lease_held` |
| 5 | **new (R6)** | run summary with `stop: {reason, detail, fingerprint?}` | `NOT_RUN` | `blocked` | `molly_budget_stop:<reason>` |
| 6 | **new (R5)** | gate refusal `{schema_version, error: gate_refused, code, message, command}` | none | `blocked` | `molly_gate_refused:<code>` |
| other, or a signal | existing | anything | none | `blocked` | `molly_crashed` |

- **Exit 1 is two things.** JSON on stdout with `verdict: FAIL` is a failed candidate. Nothing on stdout is `Failure::Read` (bad task or workflow, refused path, IO): nothing ran.
- **Exit 4**: `error` is `already_leased` (another live process holds the run; `holder` and `expires_at_ms` are set), `foreign_lease`, `lease_expired` or `lease_io_error`. Merry waits for `expires_at_ms` and reruns the same `--run-id`; it never removes a lease.
- **Exit 5 reasons**: `task_attempts_exhausted`, `fingerprint_attempts_exhausted`, `escalation_exhausted`, `token_cap_reached`, `usage_window_exhausted`, `metered_not_allowed`, `route_refused`. (`state_folder_unidentified` was a stop in run-result 1.2; since 1.3 it is a warning in `warnings` and never a stop.) `escalation_exhausted` and `route_refused` also raise an ask.
- **Exit 6 codes**: `RED_BASELINE_MISSING`, `RED_BASELINE_INVALID`, `AUTHORED_TEST_BROKEN`, `HUMAN_APPROVAL_REQUIRED` (Molly PHP's gate codes), and new `TEST_NOT_LOCKED`, `APPROVAL_DIGEST_MISMATCH`, and (1.1, R5) `DECISION_LOG_INVALID` for a decisions log that fails `molly-gate`'s checks (its `command` is `molly-gate audit`). `command` is for a person; Merry raises it as an ask and never runs it.
- Verdict to run status (`Outcome::run_status`): `PASS` succeeded, `REVIEW_REQUIRED` needs_input, `FAIL` and `NOT_RUN` failed.
- **Provider errors have no exit code of their own** (1.1). R7 records each as the attempt's outcome. `rate_limited` with no fallback allowed is exit 5 `usage_window_exhausted`; `token_cap` is exit 5 `token_cap_reached`; `unavailable` and `timeout` end the run `NOT_RUN` with exit 3 and blocker `local_model_unavailable`, as an unreachable Ollama does today; `invalid` and `unsupported` are `invalid_output` and the verdict decides the code; `interrupted` resumes under the same `--run-id`.
- Merry never passes `--demo` (plain text replaces the JSON).

Other commands, for reference: `verify` 0/1/3 like `run` and writes `verdict.json`; `call` 0 ok, 1 error, 3 unsupported; `knowledge pack` 0 ok, 3 blockers; `ask` 0 grounded, 3 abstained or rejected; `show <run-id> --json` 0, or 1 with nothing on stdout for an unknown run. The `molly-mcp` server exits 2 on a bad argument and 1 on an IO failure at start; tool errors are `molly.engineering_error.v1` results.
