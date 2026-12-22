# R6 to R7: workflow.rs fields and checks that budgets, `when` and `retry_to` want

R6 reads `Stage.when` and `Stage.retry_to` from `crates/molly-run/src/workflow.rs` as they are today. Nothing here blocks R6's tests.

## 1. Budget limits (optional)

`crates/molly-run/src/budget.rs` `Limits::default()` is 3 attempts per task and 3 per fingerprint, and `Budget::of_task` uses it. A workflow cannot change it yet. Add, in `Workflow`:

```rust
/// `budget: { attempts_per_task: 3, attempts_per_fingerprint: 3 }`; both 1 to 10, absent means 3 and 3.
#[serde(default)]
pub budget: Option<BudgetLimits>,
```

with `BudgetLimits { attempts_per_task: usize, attempts_per_fingerprint: usize }`, `deny_unknown_fields`, and `load_workflow` refusing a value outside 1 to 10 (`Limits::checked` in `budget.rs` is the check PHP makes). Then R6's follow-up changes `Budget::of_task` to take the workflow. The names match `contracts/wave0/schemas/routing-config.schema.json` `budget`.

## 2. Validate `when`

`next.rs` `runs` understands `verification.failed`, `verification.passed` and `always`; any other text counts as "does not hold", so the stage never runs. `load_workflow` should refuse a `when` outside that list so a typo is an error at load time and not a silent skip. The fixture workflow uses `when: verification.failed`.

## 3. `retry_to` targets

`next.rs` `retry_of` supports a `retry_to` that names a `verification.independent` stage (the default and today's behavior) or an `agent.patch` stage. A `retry_to` that names any other stage type (for example `route.select`, `graph.retrieve`) ends the run with the blocker `retry_to_unsupported: <uses>` before the request. When R7 adds `route.select` to `KNOWN_STAGES`, `load_workflow` may accept `retry_to: route`; R2 and R6 then add an `Action::Route` (see `docs/rust/wave1/decisions/r6.md`, decision 6).
