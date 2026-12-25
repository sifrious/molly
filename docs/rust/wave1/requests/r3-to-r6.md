# R3 to R6: two changes in `crates/molly-run/src/next.rs`

R3 merges first. Neither change is needed for R3's tests to pass; both close gaps that multi-file
apply opens. R3 did not edit `next.rs`.

## 1. Every authorized file must be shown to the model (required)

`not_shown` checks only `authorized_files.first()`. With multi-file apply, a reply may rewrite any
authorized file with its complete contents, so a file the model never saw can be overwritten
blind. Replace it with a check of every authorized file:

```rust
/// The blockers of a run whose model does not see a file that it may rewrite.
fn not_shown(plan: &Plan) -> Vec<String> {
    plan.inputs
        .task
        .authorized_files
        .iter()
        .filter_map(|file| {
            let entry = plan
                .dropped
                .iter()
                .find(|entry| entry["path"].as_str() == Some(file.as_str()))?;
            let reason = why(plan, entry);
            Some(format!("authorized_file_not_shown: {file} ({reason})"))
        })
        .collect()
}
```

and in `hopeless`: `blockers.extend(not_shown(plan));` in place of the `if let Some(shown)`.
For a one-file task the blocker is byte-identical to today's.

## 2. Keep the `</file>` trim off the files envelope (optional)

`after` calls `new_contents(&plan.inputs.task, &plan.pack, code)` on every reply. For a task with
2+ files the code is the files envelope (JSON), which never ends with `\n</file>\n`, so this is
harmless, and R3 has since put the guard in `prompt.rs` `new_contents` itself, so this item is
closed. For the record, the alternative was:

```rust
let code = if crate::reply::wants_files(&plan.inputs.task) {
    code
} else {
    new_contents(&plan.inputs.task, &plan.pack, code)
};
```

## What R3's run loop does that R6 should know

- `run.rs` now applies `Action::Apply { code }` through `reply::edits` and `Workspace::apply`.
  When the candidate is refused (scope, protected path, link, duplicate, bad envelope), nothing
  is written and `run.rs` feeds `next` an empty diff. `next` answers `Action::Verify` as usual,
  and `run.rs` journals, without calling the verifier, the verdict
  `{"outcome": "FAIL", "blockers": ["candidate_refused", "<reason>", ...], "refused_by": "molly-run"}`
  with `"diff": ""`. It is a FAIL like any other, so R6's attempt and fingerprint budgets count
  it. A fingerprint built from `blockers` sees `candidate_refused` first.
- Each verify result in the journal now also has `"files": [{"path", "sha256", "bytes"}]`, one
  per file the reply named.
