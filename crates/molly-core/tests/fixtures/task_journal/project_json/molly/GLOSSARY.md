# Project glossary

<!-- molly:glossary:start -->
## Molly terms

Molly updates this marked section with the project journal. Add project-specific definitions outside the section.

- Task: A saved request, editable file scope, and required Pest test. The UUID stays the same when its nickname changes. The required test is protected unless the task explicitly allows test edits. Source: `package:sifrious/molly/src/Journal/JournalRenderer.php`
- Nickname: An optional readable task reference. Commands also accept the task UUID. Source: `package:sifrious/molly/src/Journal/JournalRenderer.php`
- Attempt: One saved run linked to a task. Retrying creates another attempt without replacing earlier evidence. Source: `package:sifrious/molly/src/Journal/JournalRenderer.php`
- Verification: The recorded Pest result and counts. A skipped or missing check is not a pass. Source: `package:sifrious/molly/src/Journal/JournalRenderer.php`
- Tarpit review: Seven checks, A through G, with evidence and findings for the supplied files. A clean review is not a full repository audit. Source: `package:sifrious/molly/src/Journal/JournalRenderer.php`
- Accidental complexity: A finding whose removal preserves the required behavior. A blocking finding prevents completion. Source: `package:sifrious/molly/src/Journal/JournalRenderer.php`
- Clever measurements: Recorded code-structure measurements before and after changes. They remain separate from Tarpit findings. Source: `package:sifrious/molly/src/Journal/JournalRenderer.php`
- Project journal: A generated view of saved tasks and attempts in creation order. Stable task and run UUIDs identify the entries. Task journals also list recorded lifecycle events from `.molly/lifecycle.jsonl`. Source: `package:sifrious/molly/src/Journal/JournalRenderer.php`
- Recorded pull request: A human-opened GitHub pull request URL stored after molly:pr-opened --approve. Molly does not open the pull request. Source: `package:sifrious/molly/src/Journal/JournalRenderer.php`
- Recorded merge: A 40-character merge commit SHA stored after molly:merged --approve. Molly does not merge. Source: `package:sifrious/molly/src/Journal/JournalRenderer.php`
- Handoff: A bounded envelope for a child Bloom workspace. The recipient cannot widen file scope, edit the protected test, or merge. Source: `package:sifrious/molly/src/Journal/JournalRenderer.php`

The database records remain the source of truth. Editing this file or JOURNAL.md does not change a task or its attempts.
<!-- molly:glossary:end -->
