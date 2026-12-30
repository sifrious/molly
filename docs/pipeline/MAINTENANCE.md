# Post-merge maintenance

The pipeline coordinator stores monitoring evidence in its existing durable local journal. It does not poll hosts, run checks, create tasks or send a summary. Its status output is the input to a future authorized scheduler or review surface, not proof that one is running.

Send one JSON request per call to `molly-core pipeline "$DB"` as usual. Examples below show the event object, nested as `{"event":EVENT}`. Each event is bound to one pinned ticket. Time values are trusted UTC epoch seconds supplied by the caller, not sampled by the replay engine. Evidence fields are lowercase SHA-256 digests of distinct trusted receipts; the caller retains those receipts and authenticates their source.

| Event | Fields besides event name and ticket | Effect |
| --- | --- | --- |
| `plan_maintenance` | `plan: {duration_seconds, check_every_seconds}` | Set an immutable policy before the first merge receipt. For a seven-day window with a daily check, use 604800 and 86400. Without a policy nothing is scheduled. |
| `merged` | `attempt, repo, verified_sha, merge_sha, at, evidence_sha256` | Start the clock only after a trusted successful merge receipt for the exact current verified attempt. The merge commit can differ from the verified branch commit. Neither a push nor passing CI implies a merge. |
| `maintenance_verification` | `attempt, repo, merge_sha, at, evidence_sha256, terminal_failure` | Record a verification during the active window and set the next due time. Terminal failure is sticky and sends the matching verified attempt to rework through existing gates. |
| `maintenance_follow_up` | `attempt, repo, merge_sha, at, evidence_sha256` | Record follow-up evidence after at least one verification. Multiple distinct follow-ups are allowed before the window ends. |
| `maintenance_status` | `at`, optional `attempt` | Read without appending (latest window if no attempt). Returns the window and a typed pending verification or summary when applicable. |
| `maintenance_summary` | `attempt, repo, merge_sha, at, evidence_sha256` | Record one summary receipt at or after the end. Retries and later alternative summaries cannot duplicate it. |

The active interval is half-open: `[started_at, ends_at)`. Both verification and follow-up can occur while maintenance remains active; a summary doesn't have to wait to start gathering evidence. A later verified repair merge may start a separate window; status can still read the old attempt, and old evidence cannot reopen a newer attempt. The latest verification receipt is not an overall success: check the terminal-failure field. The journal retains accepted prior receipts; the projection shows the latest of each kind. Pending effects report intent only. No GitHub evidence poller, notification, Todoist adapter, or actual verification scheduler is installed by this change.
