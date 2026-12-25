# R3 to the lead: tell the model about the files envelope (`crates/molly-run/src/prompt.rs`)

**Resolved.** The lead ruled that `prompt.rs` is R3's; R3 made this change itself, with tests.

`prompt.rs` has no owner in the wave 1 table, so R3 did not edit it. Until this change lands, a
task with two or more authorized files gets a prompt that asks for the contents of
`authorized_files[0]` alone, and R3's apply step refuses that reply (`reply_not_files_envelope`),
because for such a task the reply must be the files envelope. **Merge this with R3, or a task
with 2+ authorized files never gets past its first attempt.** A task with one file is unchanged.

## Why

R3's `crates/molly-run/src/reply.rs` decides the reply format from the task, never from the
reply: `reply::wants_files(task)` is `authorized_files.len() > 1`, and then the code block must
be one JSON object, the files envelope, which `reply::edits` reads:

```json
{"summary": "Why the files change", "files": [{"path": "src/a.rs", "content": "complete new contents"}]}
```

`summary` is required and not blank, `files` is a non-empty list, each entry has exactly `path`
and `content`, and no other key is allowed. This matches PHP's
`GenerateChanges::validateProposal` (corpus `resources/parity/proposal-scope/`).

## The change

In `crates/molly-run/src/prompt.rs`:

```rust
/// What the prompt calls the repository, and the word behind the three backticks.
fn language(task: &Task) -> (&'static str, &'static str) {
    let target = &task.authorized_files[0];
    let block = if crate::reply::wants_files(task) { Some("json") } else { None };
    if target.ends_with(".rs") {
        ("a small Rust crate", block.unwrap_or("rust"))
    } else if target.ends_with(".php") {
        ("a PHP project", block.unwrap_or("php"))
    } else {
        ("a repository", block.unwrap_or(""))
    }
}
```

and replace the closing instruction in `prompt_with_evidence`:

```rust
    if crate::reply::wants_files(task) {
        let paths = task
            .authorized_files
            .iter()
            .map(|path| format!("`{path}`"))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = write!(
            text,
            "\nReply with a single ```json code block and nothing else. It holds one JSON object: {{\"summary\": \"why the files change, in one sentence\", \"files\": [{{\"path\": \"the path of the file\", \"content\": \"the complete new contents of the file\"}}]}}. Name each file that you change once, with its complete new contents, and leave out a file that stays as it is. You may change only {paths}. Do not change any other file, and never a test.\n"
        );
    } else {
        let _ = write!(
            text,
            "\nReply with the complete new contents of `{target}` in a single ```{block} code block and nothing else. Do not change any other file.\n"
        );
    }
```

`new_contents` (the `</file>` trim) reads `authorized_files[0]` from the pack and only strips a
trailing `\n</file>\n`, which a JSON object never ends with, so it can stay as it is. It is still
worth guarding with `if crate::reply::wants_files(task) { return code; }` so the trim never
applies to the envelope.

## Tests to add with it

- `prompt::tests`: a task with two authorized files asks for a ```json block, names every
  authorized file, and does not say "complete new contents of `<first file>`".
- `tests/next_reply.rs`: for a two-file task, a reply with no code block gets the repair
  feedback "Your reply had no ```json code block."

The existing single-file prompt bytes stay the same, so the recorded fixtures under
`crates/molly-run/fixtures/recorded/` do not change.
