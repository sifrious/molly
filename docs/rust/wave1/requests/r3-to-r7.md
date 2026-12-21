# R3 to R7: two changes in files R7 owns

R3 merges first. Neither change is needed for R3's tests to pass. R3 did not edit these files.

## 1. `crates/molly-run/src/accounting.rs`: a refused reply is `invalid_output`

`answered` (around line 83) gives `patch_proposed` to every `Reply::Code` that has a verify
result. With multi-file apply, a reply can hold a code block and still not be a patch: when the
files envelope cannot be read, or a file is over the size limit, `run.rs` journals a verify result
that molly-run wrote itself:

```json
{"diff": "", "verdict": {"outcome": "FAIL", "blockers": ["candidate_refused", "reply_not_files_envelope: ..."], "refused_by": "molly-run"}}
```

Such an attempt proposed no patch. The change:

```rust
(Reply::Code(_), Some(verified)) if unreadable(&verified) => ("invalid_output", json!("FAIL")),
(Reply::Code(_), Some(verified)) => {
    ("patch_proposed", verified["verdict"]["outcome"].clone())
}
```

with

```rust
/// Whether molly-run refused the reply before any file was read out of it.
fn unreadable(verified: &Value) -> bool {
    verified["verdict"]["refused_by"] == "molly-run"
        && verified["verdict"]["blockers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|blocker| {
                blocker.starts_with("reply_not_files_envelope: ")
                    || blocker == "reply_names_no_file"
                    || blocker.starts_with("file_too_large: ")
            })
}
```

A reply refused for a path (`unauthorized_path`, `protected_path`, ...) stays `patch_proposed`
with verdict `FAIL`: it was a patch, the run refused to write it. The verdict stays `FAIL` rather
than `NOT_RUN`, as the journal has it, so `attempt.v1` and the verdict agree.

## 2. `crates/molly-run/src/workflow.rs`: the size limit of one file

`reply::MAX_FILE_BYTES` (65536, as PHP's `molly.max_file_bytes`) is a constant today, and `run.rs`
calls `reply::edits`, which uses it. `reply::edits_within(task, code, max_file_bytes)` takes any
limit. When R7 adds a workflow setting for it (for example `runtime.max_file_bytes`, optional,
default 65536), `run.rs` changes one line:

```rust
let named = match edits_within(task, code, plan.inputs.workflow.max_file_bytes()) {
```

The `apply` function in `run.rs` would then take the limit as an argument. This change in
`run.rs` is R3's to make, or R7's at merge, whichever lands second.
