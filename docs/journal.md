# Journals and decisions

Molly can write what it knows about a task to Markdown files you can read without Artisan, and it can record a decision you made in a file you commit. The database stays the source of truth; the Markdown is a view of it.

## Export a task journal

```bash
php artisan molly:journal ready-check
```

Molly writes `.molly/journal/TASK_UUID.md` with the request, the file scope, the protected test, each attempt's state, Pest counts, Tarpit checks and findings, Clever measurements with their warnings and limitations, the recorded pull request or merge if there is one, the display status, and the lifecycle events. The events include lines of `.molly/lifecycle.jsonl` that Molly did not write. Run it again after another attempt to refresh the file. Missing evidence is written as missing.

## The project journal and glossary

`molly:journal --project` writes `.molly/JOURNAL.md` and `.molly/GLOSSARY.md` for the workspace:

```bash
php artisan molly:journal --project
php artisan molly:journal --project --workspace=/path/to/app
php artisan molly:journal ready-check --project
```

The journal lists the saved tasks and their attempts. The glossary has a section Molly maintains and room for your own project terms outside it.

Molly writes these files only when you run the command. Creating, running, or merging a task does not change them, so the journal shows the records as they were when the command last ran, and says so at the top. Run the command again to bring it up to date. A journal from a release that refreshed the file after each run stays on disk as it was, without that line, until you do.

Without a task, `--project` writes the files for the workspace of the current app, or the one named by `--workspace`. With a task, it also writes that task's journal, `.molly/journal/TASK_UUID.md`, and uses the task's workspace. Its `--json` document then carries the `path` and `attempt_count` that `molly:journal TASK` prints, with the project journal keys. When Molly cannot write the files, the document has `status: unavailable` with the `reason`, and the command exits 1. Nothing is recorded on the task, so a task in `--json` output has no `journal_status`.

`molly:task` and the task page show the path of the project journal when the file exists, and the command that writes it.

## Export without PHP

`molly-core journal TASK`, `molly-core journal --project` and `molly-core journal TASK --project` write the same files as the Artisan command, from the application's SQLite database, which they open read-only. Pass `--database` for a database that is not `DB_DATABASE` or `database/database.sqlite` in the workspace. The Markdown files, the `--json` document, the exit code and the failure line on stderr are the same as PHP's. Dates print as UTC. See the [README](../README.md) for the limits.

`php artisan molly:glossary --json` lists the Molly terms with their links. The source link resolves from the workspace: `vendor/sifrious/molly/src/Journal/JournalRenderer.php` when Molly is installed with Composer, or `src/Journal/JournalRenderer.php` in a Molly checkout. When Molly's source is not under the workspace, the link has kind `package_source` and a `package:sifrious/molly/` prefix instead of a path. Each term's `provenance.source` uses the same path.

In `.molly/GLOSSARY.md`, each Molly term ends with its source. The Markdown link is relative to `.molly`, such as `../vendor/sifrious/molly/src/Journal/JournalRenderer.php`, so it opens from the file. A `package:` source is shown as text, not a link.

## Handoff envelopes

```bash
php artisan molly:handoff ready-check --from=SENDER_UUID --to=RECIPIENT_UUID --approve
```

Molly saves the envelope to `.molly/handoffs/HANDOFF_ID.json` and prints it with that path. The envelope names the task, its latest attempt, the files the recipient may change, and the protected test. It also carries the task status, the Pest result, and up to three Tarpit findings from that attempt, and the context you passed with `--context`, with secrets redacted. If Molly cannot save the file, it does not record the handoff. See [Bloom](bloom.md#hand-a-task-to-another-workspace).

## Keep them out of Git

Journals and handoff envelopes can contain task descriptions and review text, so read them before sharing. Molly writes them with owner-only permissions, `0700` for directories and `0600` for files, and adds an ignore rule inside `.molly/.gitignore`. When `.molly/`, `.molly/journal/` or `.molly/handoffs/` already exists with group or other access, the export removes that access and leaves the owner's bits as they are. It adds the same rule before it saves a task's baseline in `.molly/baselines/`, which is a copy of the files the task may change. When it cannot write the rule, `molly:create` fails and saves no task. Keep `.molly/` ignored in your repository as well. `molly:project-init` adds `.molly/` and `/storage/molly/` to the application's `.gitignore` when they are missing; no other command edits it.

## Record a decision

```bash
php artisan molly:decide --title="Keep Pest required" \
  --body="Pest remains the completion gate for every task."
```

Molly writes `docs/decisions/YYYY-MM-DD-keep-pest-required.md` in the workspace. Running the same title and body again on the same day leaves the file unchanged. Add `--task=ready-check` to link the decision to a task. Commit the file if the repository should keep it; Molly does not commit for you.

## Next

- [Tasks](tasks.md)
- [Verification](verification.md)
