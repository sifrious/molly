# Command log

Molly copies every saved [lifecycle event](tasks.md#event-history) to a command log: one record per event, each linked to the record before it. You can read the records back, check that none were changed or removed, and send a sealed summary to a needs-you hub.

The rows of `molly_lifecycle_events` own the history, and the command log is a copy. Molly writes it after the database transaction commits, so an event that was rolled back is never logged. When a write fails, Molly reports the error to Laravel's log and the task goes on. The next event Molly records in that workspace also adds the missing records.

## What a record holds

Each record is one JSON line in `.molly/commands/YYYY-MM-DD.jsonl`, one file per UTC day, in the workspace:

| Field | Meaning |
| --- | --- |
| `sequence` | 1, 2, 3, and so on, across days |
| `event_id` | The ID of the lifecycle event |
| `command` | The lifecycle event type, such as `agent_started` or `command.failed` |
| `sent_at` | When the event happened, in UTC |
| `machine` | `machine_name` from the needs-you config, else the host name |
| `agent` | The agent in the run's saved settings, or `null` when the event has no saved run |
| `session` | The run ID, when the event belongs to a run |
| `item` | The task ID |
| `ticket` | A ticket ID such as `MME-123`, from the event's `ticket` payload key. When `MOLLY_TICKET` is set, Molly saves it with each event that names no ticket |
| `result` | `ok` or `failed` |
| `sealed` | The event payload, encrypted, or `null` |
| `previous_hash`, `hash` | SHA-256 links between records, so an edit, removal or reordering shows up |

`result` is `failed` for `failed`, `command.failed`, `edits_rejected` and `start_refused`, and for any event whose payload says `passed`, `success` or `ok` is `false`, or whose `state` is `FAIL`, `FAILED` or `ERROR`.

## Private details

Prompts, replies, errors and every other payload field are encrypted on this Mac before they are written. Molly uses the needs-you health format (`x25519-hkdf-sha256-aes256gcm`), sealed to the health public key, so the same private key that reads health reports opens them. The public key comes from `health_public_key` in the needs-you config, or `NEEDS_YOU_HEALTH_PUBLIC_KEY`.

Without a public key, records keep the readable fields and drop the payload. Molly never writes the payload to this log in plain text. The database and `.molly/lifecycle.jsonl` still hold the payload as before, after secret redaction. Adding a key later does not add the payloads to records already written.

## Read it back

```bash
php artisan molly:commands                       # every record, in order
php artisan molly:commands --ticket=MME-123      # one ticket's history
php artisan molly:commands --session=RUN_ID      # one run
php artisan molly:commands --unseal --json       # with payloads, on the Mac that holds the private key
php artisan molly:commands --verify              # check hashes and links; exits 1 when the chain is broken
php artisan molly:commands --prune               # delete day files past the retention setting
```

Replay here means reading the history back in order, filtered by ticket, run or task. Molly does not run the steps again.

## Hub reports

After it updates the log, Molly sends a health report to `POST /api/v1/health` on the needs-you hub, at most once every five minutes. The hub can read the reporter (`molly`), agent (`molly`), kind (`service`), status, and sent time. Everything else is sealed: a one-line summary, counts, whether the hash chain is intact, and the last 20 records without their payloads. The status is `warn` when the last command failed or the chain is broken.

The report needs `url`, `token` and `health_public_key` from the needs-you config (`~/.config/needs-you/config`, or `NEEDS_YOU_CONFIG`), or the matching `NEEDS_YOU_*` variables. When any is missing, Molly skips the report. A report the hub refuses, or a hub that does not answer within five seconds, never stops a run. Molly reports the error to Laravel's log and tries again after the interval.

```bash
php artisan molly:hub-report --dry-run           # what would be sent and what would be sealed
php artisan molly:hub-report                     # send now
```

## Settings

`config/molly.php`, under `command_log`:

| Key | Default | Meaning |
| --- | --- | --- |
| `enabled` | `true` (`MOLLY_COMMAND_LOG`) | Turn the log off |
| `retention_days` | `30` (`MOLLY_COMMAND_LOG_RETENTION_DAYS`) | Files older than this are deleted when Molly adds a record and by `--prune`. The newest file always stays. `null` keeps them all |
| `events` | `['*']` | Lifecycle event types to log, such as `['approval_requested', 'failed']` |
| `ticket` | none (`MOLLY_TICKET`) | The ticket saved with each event that names none |
| `hub.send_on_record` | `true` (`MOLLY_HUB_REPORTS`) | Send reports as records are written |
| `hub.reporter` | `molly` (`MOLLY_HUB_REPORTER`) | The reporter name on the hub |
| `hub.interval_seconds` | `300` | Least time between reports, and the interval the hub uses for freshness |
| `hub.timeout_seconds` | `5` | How long to wait for the hub |
| `hub.recent_commands` | `20` | Records included in each sealed report |
| `hub.config_file` | `~/.config/needs-you/config` (`NEEDS_YOU_CONFIG`) | The needs-you sender config |

## Limitations

- The first time Molly writes the log, it adds the saved events of the retention period. Turning the log on again, adding an event type, or keeping more days does the same for the events it left out, so a record can come after a record of a later event.
- Events that are only in `.molly/lifecycle.jsonl`, such as those from another program or an earlier version of Molly, are not in the command log.
- The log covers PHP tasks. A run of `molly-core run` has its own record in `journal.jsonl`.
- The links show a change inside the log. They do not show that records were cut from its end, and somebody who can write the files can compute new links.
- The log is per workspace. Two workspaces on one Mac keep separate sequences.
- Pruning removes whole days, so the oldest remaining record links to one that is gone. `--verify` reports this as `starts_after_pruned`, not as a broken chain.
- The hub keeps only the latest report per reporter, not history.
