# Command log

Molly records every step of a task as a command: one record per lifecycle event, in the order it happened. Records are only ever appended. You can read them back, check that none were changed or removed, and send a sealed summary to a needs-you hub.

## What a record holds

Each record is one JSON line in `.molly/commands/YYYY-MM-DD.jsonl`, one file per UTC day, in the workspace:

| Field | Meaning |
| --- | --- |
| `sequence` | 1, 2, 3, and so on, across days |
| `command` | The lifecycle event type, such as `agent_started` or `command.failed` |
| `sent_at` | When the event happened, in UTC |
| `machine` | `machine_name` from the needs-you config, else the host name |
| `agent` | The configured `molly.agent` |
| `session` | The run ID, when the event belongs to a run |
| `item` | The task ID |
| `ticket` | A ticket ID such as `MME-123`, from the event's `ticket` payload key or `MOLLY_TICKET` |
| `result` | `ok` or `failed` |
| `sealed` | The event payload, encrypted, or `null` |
| `previous_hash`, `hash` | SHA-256 links between records, so an edit, removal or reordering shows up |

`result` is `failed` for `failed`, `command.failed`, `edits_rejected` and `start_refused`, and for any event whose payload says `passed`, `success` or `ok` is `false`, or whose `state` is `FAIL`, `FAILED` or `ERROR`.

## Private details

Prompts, replies, errors and every other payload field are encrypted on this Mac before they are written. Molly uses the needs-you health format (`x25519-hkdf-sha256-aes256gcm`), sealed to the health public key, so the same private key that reads health reports opens them. The public key comes from `health_public_key` in the needs-you config, or `NEEDS_YOU_HEALTH_PUBLIC_KEY`.

Without a public key, records keep the readable fields and drop the payload. Molly never writes the payload to this log in plain text. The lifecycle log, `.molly/lifecycle.jsonl`, still holds the payload as before, after secret redaction.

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

After a record is written, Molly sends a health report to `POST /api/v1/health` on the needs-you hub, at most once every five minutes. The hub can read the reporter (`molly`), agent (`molly`), kind (`service`), status, and sent time. Everything else is sealed: a one-line summary, counts, whether the hash chain is intact, and the last 20 records without their payloads. The status is `warn` when the last command failed or the chain is broken.

The report needs `url`, `token` and `health_public_key` from the needs-you config (`~/.config/needs-you/config`, or `NEEDS_YOU_CONFIG`), or the matching `NEEDS_YOU_*` variables. When any is missing, Molly skips the report. A report the hub refuses, or a hub that does not answer within five seconds, never stops a run.

```bash
php artisan molly:hub-report --dry-run           # what would be sent and what would be sealed
php artisan molly:hub-report                     # send now
```

## Settings

`config/molly.php`, under `command_log`:

| Key | Default | Meaning |
| --- | --- | --- |
| `enabled` | `true` (`MOLLY_COMMAND_LOG`) | Turn the log off |
| `retention_days` | `30` (`MOLLY_COMMAND_LOG_RETENTION_DAYS`) | Day files older than this are deleted when a new day starts and by `--prune`. `null` keeps them all |
| `events` | `['*']` | Lifecycle event types to log, such as `['approval_requested', 'failed']` |
| `hub.send_on_record` | `true` (`MOLLY_HUB_REPORTS`) | Send reports as records are written |
| `hub.reporter` | `molly` (`MOLLY_HUB_REPORTER`) | The reporter name on the hub |
| `hub.interval_seconds` | `300` | Least time between reports, and the interval the hub uses for freshness |
| `hub.timeout_seconds` | `5` | How long to wait for the hub |
| `hub.recent_commands` | `20` | Records included in each sealed report |
| `hub.config_file` | `~/.config/needs-you/config` (`NEEDS_YOU_CONFIG`) | The needs-you sender config |

## Limitations

- The log is per workspace. Two workspaces on one Mac keep separate sequences.
- Pruning removes whole days, so the oldest remaining record links to one that is gone. `--verify` reports this as `starts_after_pruned`, not as a broken chain.
- The hub keeps only the latest report per reporter, not history.
