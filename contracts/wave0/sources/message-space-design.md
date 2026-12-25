# Message space for Merry and Molly: design

2026-12-21 · Proposal, not built. Checked against Merry `c7bf46f9` and Molly `703ad8e`.

## The result

One place where Merry and Molly message each other directly, where Mary talks to either of them live, and where Needs-you asks are answered. It ships as an optional addition to Needs you, off by default, with a web UI and a native app.

## What exists today

| Piece | Merry | Molly |
| --- | --- | --- |
| Needs you | `App\Support\NeedsYou` stores asks in `person_asks`. Agents ask through the `merry_needs_you_ask` MCP tool, people through `php artisan merry:needs-you ask`. The queue is on the home page and each project todo page. | `/molly/needs-you` (Inertia, `Pages/NeedsYou/Index.jsx` and `Show.jsx`). Decisions are lines in `decisions.jsonl` with the choices `accepted`, `rejected`, `set_aside`, `reopened`. |
| Messages | `/messages` is a read-only feed of Telegram and Claude Code transcripts. It is not a channel anyone can write to. | `ConversationStore` saves conversations as redacted JSON files. |
| Live updates | Laravel Reverb is installed. Loop steps already broadcast `TrackActivity` on `tracks.{goal}`. | None. |
| Agent coordination | `LoopSteps` records `step.entered` and `step.exited`. | `LocalAgentBus` handles task claims and leases. It carries no messages. |
| Native app | None. | Bloom, a macOS app. |

Nothing today lets Merry and Molly send each other a message.

## Participants and threads

Three participants: `merry`, `molly` and `person`.

| Thread | Who is in it | Tied to |
| --- | --- | --- |
| Work thread | Merry and Molly, with the person able to read and join | One track or task |
| Merry | The person and Merry | Nothing, or a subject the person picks |
| Molly | The person and Molly | Nothing, or a subject the person picks |

## The message

```json
{
  "id": "01JG...",
  "thread": "work:MOB-104",
  "from": "merry",
  "to": "molly",
  "kind": "handoff",
  "subject": {"track": 412, "task": null},
  "body": "Optional markdown, up to 4,000 characters",
  "payload": {"handoff_digest": "sha256:..."},
  "refs": ["run:836", "shot:before/cancel-step-1.png"],
  "reply_to": null,
  "created_at": "2026-12-21T19:00:00Z",
  "expires_at": "2026-12-28T19:00:00Z",
  "pinned": false
}
```

| Kind | Sent by | Payload |
| --- | --- | --- |
| `handoff` | Merry | The digest of `handoff.json` |
| `route` | Molly | Model tier, rules matched, reason |
| `verdict` | Molly | PASS, FAIL or REVIEW\_REQUIRED, with the run id |
| `error` | Either | Category, step, what was tried |
| `question`, `answer`, `note` | Anyone | Free text |
| `ask` | Either agent | The Needs-you fields: question, why, recommendation, choices, tickets, key |
| `decision` | The person only | The choice and an optional note |

Typed kinds are read by code, so most agent-to-agent traffic costs no model tokens. Free text is kept for `question`, `answer` and `note`.

## Store, log and clean-up

- **Store.** One table, `agent_messages`, in Merry’s database. Merry is the host because it already runs Reverb, the scheduler and the Needs-you store.
- **Log.** Every message is also appended to a daily file, `storage/messages/YYYY-MM-DD.jsonl`, so the agent-to-agent record can be read without the app.
- **Redaction.** Secrets are redacted on write, as Molly’s `SecretRedactor` already does for conversations and decisions.
- **Clean-up.** A daily command deletes messages and log files older than `MERRY_MESSAGES_KEEP_DAYS` (default 7), next to the existing `merry:operations prune`. It records how many it removed.
- **What is kept.** A message is pinned, and survives clean-up, when it is an `ask` that is still open, a `decision`, or cited as evidence by a stage. Decisions are records, not chatter.

## Transport

| Who | How |
| --- | --- |
| Agents | Three new Merry MCP tools: `merry_message_send`, `merry_message_read` (by cursor, so an agent reads only what is new) and `merry_message_threads`. |
| The UI | A Reverb channel per thread, `messages.{thread}`. |
| The person | The composer writes to the same table. A message to an agent starts one agent turn with a narrow profile: read-only tools, and the model tier chosen by the Route rules. |

## Rules

1. **Only the person sends a `decision`.** The MCP tools refuse that kind, as Molly’s MCP refuses human decisions today.
2. **A claim carries a reference.** An agent message that states a result names the run, shot or file behind it in `refs`.
3. **Agents cannot loop.** A work thread stops at 20 agent messages in an hour with no new evidence and no person message, and raises an ask.
4. **An agent reads by cursor.** It never loads a whole thread. A thread summary (last verdict, open asks, current stage) is computed in code.
5. **Ask-writing rules still apply.** An `ask` follows `docs/needs-you.md`: every subject named, paths with lines, one answerable question.

## Needs you

`person_asks` stays the one store of truth.

- An `ask` message creates or updates the `person_asks` row with the same `key`.
- Answering in the thread writes the answer to that row. Answering on the queue posts a `decision` message into the thread. Either way both places agree.
- Molly’s inbox items (run, task, plan, ticket) appear as asks through an adapter. The person’s answer is written back with `Decisions::record`, by the person’s action only.

## The web UI

A Livewire page in Merry, added as a **Space** tab in the Messages shell and linked from every Needs-you card.

| Area | What it shows |
| --- | --- |
| Left column | Threads, grouped as Work, Merry and Molly, with unread counts and open asks first. Presence chips for both agents, fed by `merry:heartbeat`. |
| Centre | The conversation. Typed messages render as cards: hand-off, route, verdict with a live run status, ask with its choices as buttons, before and after shots side by side. |
| Right column | The subject: track stage and why it stands there, open asks, the evidence filed, links to the track, task and run pages. |
| Composer | A recipient picker for Merry or Molly, and a subject picker. |
| Log tab | Agent-to-agent messages only, with the day each one will be removed. |

| Task | Clicks from the open app |
| --- | --- |
| See who is online | 0 |
| Answer an ask | 1 |
| Open a thread | 1 |
| Message an agent | 1, then type |
| Read the agent-to-agent log | 1 |
| Open the run behind a verdict | 2 |

## The native app

- **Build it with NativePHP**, so the web UI’s Livewire views are reused. Merry is already Laravel and Livewire.
- **Desktop first.** A macOS app with a menu bar item showing the open-ask count and agent presence, and notifications for new asks and failed verdicts.
- **Mobile second.** An iOS app for the two things worth doing from a phone: answering an ask with its choice buttons, and doing a device step with the steps and a Pass button on screen.
- **Optional.** The whole space sits behind `MERRY_MESSAGE_SPACE`, off by default. With it off, Needs you works as it does today.

## Phases

| Phase | Delivers | Done when |
| --- | --- | --- |
| 1 | Table, daily log, MCP tools, clean-up command | Merry and Molly exchange a hand-off and a verdict in a test; an 8-day-old message is removed and a pinned one is kept |
| 2 | Needs-you bridge | An ask answered in either place shows as answered in both |
| 3 | Web UI, live | A verdict appears in an open thread without a reload |
| 4 | Person-to-agent turns | A question to Merry gets an answer with references |
| 5 | macOS app | The menu bar count matches the queue |
| 6 | iOS app | An ask is answered from the phone |

## Open questions

1. **Which Needs you is the home?** This design assumes Merry’s, because it has the MCP tool and the database. Molly’s inbox would feed into it.
2. **How does the phone reach the Mac?** Both apps are local-only today, and Molly’s UI has no login. A phone app needs a network path and sign-in before anything leaves loopback.
3. **Bloom or a new app?** Molly’s Bloom is already a macOS app. Extending it is the alternative to a NativePHP build.
4. **Does Molly keep its own MCP server?** One MCP surface is simpler to permission.
5. **Is 7 days right, and should pinned messages ever expire?**
