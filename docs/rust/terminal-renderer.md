# Terminal renderer (MME-9404)

`molly-core render` draws one terminal frame of a Molly workspace from workspace events. The code is in `crates/molly-core/src/term_render/`. It is plain Rust on the crates `molly-core` already had (`serde`, `serde_json` and `sha2`), so it needs no Node, no terminal UI crate and no network, and `cargo test --offline` builds and tests it.

The [rebuild plan](rebuild-plan.md#overlap-with-other-lanes) leaves the terminal UI library of MOLLY-RUST-09 to MME-9404. The answer is this native renderer. An external terminal UI stays optional, behind the adapter described in [Backends and adapters](#backends-and-adapters).

## Run it

```sh
cargo build -p molly-core

# The built-in sample: two sessions, four workers and nine tasks.
./target/debug/molly-core render --scene molly-status
./target/debug/molly-core render --scene evidence-dag --mode plain --width 160 --height 40
./target/debug/molly-core render --scene code-trace --mode reduced-motion --tick-ms 900

# Events from a file or stdin, as JSON lines or one JSON array.
./target/debug/molly-core render --scene molly-status --events run-events.jsonl --mode json
```

| Option | Default | Meaning |
| --- | --- | --- |
| `--scene` | required | `evidence-dag`, `code-trace` or `molly-status`. |
| `--events <path or ->` | the built-in sample | The event log. `-` reads stdin. |
| `--mode` | `ansi` | `ansi`, `reduced-motion`, `colorless`, `plain` or `json`. See [Modes](#modes). |
| `--width`, `--height` | 80 and 24 | Up to 1000 columns and 500 rows. 0 is allowed and draws nothing. |
| `--tick-ms` | `at_ms` of the last event | The visual clock of the final frame. It moves spinners and the code trace. It never filters events. |
| `--seed` | 0 | Shifts the phase of each spinner. |
| `--keys` | none | Keys applied after the last event, separated by commas. See [Keys](#keys). |
| `--burst-budget` | 1 | Frames that may render in one 100 ms window. See [Backpressure](#backpressure). |
| `--cache-off` | off | Load and check the assets again for every frame. The output is the same bytes. |
| `--backend` | `native` | The backend that encodes the final frame. |
| `--adapter <name>=<program>` | none | Registers an external adapter. Give it once per adapter. |
| `--replay-check` | off | Runs the whole render twice and exits 1 unless both runs print the same bytes and the same frame digests. |

The command exits 0 when it printed the frame and 2 on a usage error. It exits 1 with the reason on stderr and nothing on stdout when the events cannot be read or parsed, an asset fails its digest, the backend is unknown, an adapter fails, or the replay check finds a difference.

The sample stream is `crates/molly-core/src/term_render/sample_events.jsonl`. Copy it to start a log of your own.

## How a frame is made

| File | Contents |
| --- | --- |
| `events.rs` | `WorkspaceEvent`, `RunState` and the `WorkspaceSnapshot` that events fold into. |
| `navigator.rs` | `KeyEvent`, `NavigationState`, `FrameScheduler` and `BackpressurePolicy`. |
| `scene.rs` | `SceneContract`, `RenderClock`, `Viewport`, `RenderMode` and `derive_frame`. |
| `scenes.rs` | The three scenes. |
| `buffer.rs` | `FrameBuffer`, `Cell`, `Style` and the frame digest. |
| `unicode.rs` | Grapheme clusters and display widths. |
| `assets.rs` | `AssetBundle`, the manifest check and `AssetStore`. |
| `backend.rs` | `TerminalBackend`, `NativeCellBackend`, `BackendRegistry` and `ExperimentalAdapterSpec`. |
| `cli.rs` | Option parsing and the render session. |

`cli::run` passes each event to `FrameScheduler::offer`, which applies the event to the snapshot and then renders or drops the frame for that event. After the last event it applies `--keys` at the tick of that event, renders the final frame at `--tick-ms` and encodes it with the selected backend.

`scene::derive_frame` draws a frame. A scene writes text and a semantic `Style` (such as `running`, `blocked` or `highlight`) into the cells of a `FrameBuffer`. A cell never holds an escape sequence. A character two columns wide takes its cell and a continuation cell. A write that would put such a character across the right edge writes a space instead, so no frame holds half a character, and no size panics, including 0 by 0.

The frame digest is SHA-256 over `molly-term-frame/1`, the scene, the mode, the size and each cell's text, style, width and continuation flag. The clock and the seed are reported beside the digest, not inside it. Two ticks that draw the same cells have the same digest.

## Events

Each event is a JSON object with `at_ms`, the timestamp of the source, and `type`.

| `type` | Fields | Snapshot change |
| --- | --- | --- |
| `session_started` | `session`, `title` | Adds the session. |
| `session_ended` | `session` | Marks the session ended. |
| `worker_started` | `session`, `worker`, `label` | Adds a worker. |
| `task_queued` | `session`, `task`, `title`, optional `worker` and `depends_on` | Adds the task in state `queued` and its dependency edges. |
| `state_changed` | `task`, `state`, optional `reason` | Sets the run state and records the transition. |
| `dependency_blocked` | `task`, `blocker`, `reason` | Adds a blocker to the task. |
| `dependency_cleared` | `task`, `blocker` | Removes the blocker. |
| `progress` | `task`, `done`, `total`, optional `unit` | Sets the reported progress. |
| `process_started` | `task`, `command` | Records the running process. |
| `process_exited` | `task`, `exit_code` | Records the exit code. |
| `verification` | `task`, `check`, `outcome`, optional `detail` | Sets the latest outcome of the check: `pending`, `passed`, `failed` or `skipped`. |
| `recovery` | `task`, `action`, `attempt` | Records a recovery action. |
| `log` | `session`, optional `worker` and `task`, `line` | Appends a log line. |

The run states are `queued`, `running`, `blocked`, `recovering`, `passed`, `failed`, `paused` and `cancelled`.

### No invented progress

The snapshot holds what the events said and nothing else.

- A task that only appears in `depends_on` has no state. The scenes show it as `unreported` and the JSON has `"state": null`.
- A state changes only on `task_queued`, to `queued` once, or on `state_changed`. A blocker does not make a task blocked, and a passed check does not make it passed.
- Progress is the last `progress` event, drawn as done/total with the unit. A task without one shows `no progress reported, N events`, where N counts the events that named the task. A task that passes keeps the last progress it reported. No scene draws a percentage.
- The clock never filters or reorders events. The same events give the same snapshot at every tick.
- The cancel key records a request. A task shows `cancelled` only after a `state_changed` event says so.

## Scenes

Row 0 of every scene is the header: an activity glyph, the title and the task counts. Failed, blocked, recovering, running and unreported come first, so a narrow header cuts the settled counts. The last row is the footer: `live`, `paused at …`, `cancel requested at …` or `quit`, then the focused pane, the number of events and the keys.

### evidence-dag

The evidence DAG lists tasks in dependency order, indented by layer. A node row has the state glyph, the task id and state, badges that count passed, failed, pending and skipped checks, and the incoming edges after `←` (`<` in `plain`). A dependency that also blocks the node is drawn in the blocked style. The detail panel shows the selected node: title, state and since when, session and worker, reported progress, blockers with reasons, each check, the last recovery action, the process and the state history. Under the details, the scene lists the blocked dependencies of every task with their reasons. At 100 columns or more the details sit beside the node list.

### code-trace

The code trace replays `assets/code-trace.json`, a `typing-script.v1` script. Each step types one line, one character every `char_ms` (7 ms in the built-in script). The clock decides the position. The frame shows the lines typed so far with line numbers, highlights the span of the active step and draws the cursor after the last typed character. In `ansi` lines appear one character at a time and the cursor blinks every 500 ms. Other modes show whole lines and a steady cursor, so ticks inside one step draw the same frame. The trace is a visual replay and changes no task.

```json
{
  "format": "typing-script.v1",
  "file": "examples/VerifyTask.php",
  "char_ms": 7,
  "steps": [
    {"text": "final class VerifyTask"},
    {"text": "    public function __invoke(Task $task): Verdict", "span": [20, 28]}
  ]
}
```

`span` is `[start, end)` in characters of `text`.

### molly-status

The status scene lists the sessions with their task counts, one row per parallel worker, the blocked dependencies with blocker ids and reasons, the recovery actions and the log tail. A worker row shows the worker's running or recovering task, or else the task whose state changed last, with its state, reported progress and title. In `ansi` each running worker has a spinner and each recovering worker a pulse, each in its own phase. Other modes show the state glyph. At 100 columns or more the log takes the right column. With fewer than 10 body rows the scene drops the headings and the session list to keep the worker rows.

## Modes

| Mode | Escape sequences | Glyphs | Motion |
| --- | --- | --- | --- |
| `ansi` | SGR colors from `theme.json` | Unicode | Spinners, pulses, typing and cursor blink. |
| `reduced-motion` | SGR colors from `theme.json` | Unicode | None. |
| `colorless` | None | Unicode | None. |
| `plain` | None, and no control character except LF | ASCII | None. |
| `json` | None | ASCII, in `lines` | None. |

In the modes without motion, the same state draws the same frame at every tick. Every state is also written as a word, such as `running` or `blocked`, so color never carries meaning alone. `reduced-motion` with its SGR sequences removed is byte for byte the `colorless` frame.

Text from events goes through `unicode::sanitize`. A tab becomes a space, any other control character becomes U+FFFD and bidirectional overrides are dropped, so an event cannot write an escape sequence to the terminal. The `json` report applies the same rule to every string and object key it prints, including the C1 controls that JSON does not escape, such as U+009B.

`json` prints one object with `scene`, `mode`, `backend` (name, capabilities and available backends), `viewport`, `clock`, `seed`, `frame_digest`, `assets` (the manifest digest and the asset bytes), `workspace`, `navigation`, `backpressure` and `lines`. `workspace` has the number of events applied, the task count for each state including `unreported`, the sessions, the workers and every task with its state, since when, progress, blockers, checks, recovery actions and transitions. `lines` is the `plain` frame. With `--replay-check` the object also has `replay_check`.

## Keys

| Key | Name in `--keys` | Effect |
| --- | --- | --- |
| Tab | `tab` | Focuses the next pane: sessions, workers, nodes, log. |
| Up and Down | `up`, `down` | Moves to the previous or next item of the pane and stops at the ends. In the log pane, scrolls one line older or newer. |
| Left and Right | `left`, `right` | In the nodes pane, moves to the first dependency or the first dependent of the focused node. In other panes, focuses the previous or next pane. |
| Enter | `enter` | On a session, focuses its first worker. On a worker, selects its task and focuses that node. On a node, shows it in the detail panel. In the log, returns to the newest line. |
| Page Up and Page Down | `pageup`, `pagedown` | Scrolls the log 10 lines older or newer. |
| p | `p` | Pauses or resumes. While paused, every frame is drawn at the tick of the pause. Events are still applied. |
| c | `c` | Records a cancel request and its tick. No task changes. |
| q | `q` | Quits. Later keys are ignored. |

## Backpressure

`FrameScheduler` splits the event clock into windows of 100 ms (`FRAME_INTERVAL_MS` in `cli.rs`). Each event asks for a frame. The first `--burst-budget` requests in a window render and the rest are dropped. The scheduler applies the event to the snapshot before it decides, so it never drops an event, and the final frame always renders with every event applied.

The JSON reports `events_processed`, `frames_rendered`, `frames_dropped` and, for each intermediate frame, its tick, the number of events applied and its digest. With the sample and the default budget of 1, the command processes 56 events, renders 17 frames and drops 40. With `--burst-budget 100` it renders 57 and drops none, and the final frame is the same.

## Backends and adapters

```rust
pub trait TerminalBackend {
    fn name(&self) -> &str;
    fn capabilities(&self) -> BackendCapabilities;
    fn encode(&self, frame: &FrameBuffer, mode: RenderMode, theme: &Theme) -> Result<String, BackendError>;
}
```

`NativeCellBackend` is the default. It writes SGR sequences from the theme in `ansi` and `reduced-motion`, and text without escape sequences in the other modes. `BackendRegistry::select` returns it unless `--backend` names a registered adapter. The name `native` is reserved.

An adapter is an external program, registered with `--adapter <name>=<program>` and selected with `--backend <name>`. Molly starts the program without a shell, writes one JSON document to its stdin and prints what the program writes to stdout.

```json
{
  "protocol": "molly-term-frame/1",
  "mode": "ansi",
  "viewport": {"cols": 80, "rows": 24},
  "theme": {"failed": "31", "running": "33"},
  "runs": [[{"style": "title", "text": "Molly workspace"}]]
}
```

`runs` has one list of style runs per row. A non-zero exit or output that is not UTF-8 fails the render with exit 1. Registering an adapter does not change the default backend. The frame digest comes from the native cells, so an adapter cannot change it. `molly-core render --scene molly-status --adapter echo=cat --backend echo` prints the document the adapter receives.

### External terminal UI compared with the native renderer

| | Native renderer | Node terminal UI, such as Ink | Rust terminal UI crate, such as Ratatui |
| --- | --- | --- | --- |
| Runtime | The `molly-core` binary. | Node.js on every machine that renders. | The `molly-core` binary. |
| New dependencies | None. `Cargo.toml` and `Cargo.lock` do not change. | An npm tree outside Cargo. | Ratatui and a terminal crate such as crossterm in `Cargo.lock`. |
| Offline build | `cargo test --offline`. | Needs `node_modules` installed first. | Needs the crates in the local Cargo cache. |
| License | MIT, this repository. | Ink is MIT, and each npm dependency has its own. | Ratatui and crossterm are MIT, and each dependency has its own. |
| Headless tests | Golden frames and SHA-256 digests in `crates/molly-core/tests/term_render.rs`. | Run under Node. | Ratatui's `TestBackend` draws into a buffer. |
| How it would plug in | The default backend. | As an adapter program. | As a `TerminalBackend` in a change that adds the crates. |
| Portability | Every target `molly-core` builds for. The output is text and SGR. | Wherever Node runs. | Wherever the crates build. |

## Principles A to G

| | Principle | Code | Tests |
| --- | --- | --- | --- |
| A | Derive frames | `scene::derive_frame` takes the scene contract, snapshot, navigation state, clock, viewport, mode and assets, and returns a `RenderedFrame`. | `golden_plain_frames_for_every_scene`, `golden_digests_for_every_scene_and_mode` |
| B | Explicit clock and seed | `RenderClock { tick_ms, frame_index }` and `SceneContract::seed`. `SceneContext::motion_frame` mixes the seed with SplitMix64. Nothing in `term_render` reads the wall clock or a random source. | `only_ansi_moves_between_ticks`, `the_seed_shifts_motion_only` |
| C | No workflow policy in animations | Scenes read the snapshot through shared references. Keys change `NavigationState` and nothing else. | `pause_freezes_the_visual_clock_and_cancel_changes_no_task`, `term_render_cancel_is_operator_state_and_quit_stops_keys` |
| D | Deterministic replay | Ordered maps only, and `--replay-check`. | `replay_gives_the_same_bytes_and_digests` |
| E | Adapter only when useful | `NativeCellBackend` by default. An adapter only when `--backend` names it. | `the_native_backend_is_the_default_and_adapters_are_explicit`, `a_registered_adapter_receives_the_frame_protocol` |
| F | Measured footprint | See [Footprint](#footprint). | |
| G | Digest-bound assets and cache-off parity | `assets/manifest.json`, `assets::load` and `AssetStore`. | `term_render_a_tampered_asset_is_refused_with_both_digests`, `assets_are_bound_to_the_digests_in_their_manifest`, `cache_off_renders_the_same_bytes` |

## Assets and digests

| File | Kind | Bytes |
| --- | --- | --- |
| `glyphs.json` | Unicode and ASCII glyph sets | 1,406 |
| `theme.json` | SGR parameters for each style | 536 |
| `scenes.json` | Scene titles, motion periods and the key hint | 717 |
| `code-trace.json` | The `typing-script.v1` script | 703 |

The files are in `crates/molly-core/src/term_render/assets/`, and `include_bytes!` compiles them into the binary. `manifest.json` lists each with its kind, size and SHA-256. Before a frame is drawn, `assets::load` refuses a file the manifest does not list, a listed file that is missing, and a file whose digest or size differs. It then parses each file, refusing unknown fields, and checks that every glyph is one column wide, that the ASCII set is printable ASCII, that the theme names known styles with only digits and semicolons, and that each span lies inside its text. Changing the `failed` color in `theme.json` from `31` to `5;31` without updating the manifest fails the render with exit 1:

```text
asset theme.json digest mismatch: the manifest has sha256:3fc129742f1316b54bab746c7628aec7bdd23bd37efb489415992cdba04d4bee, the file is sha256:f6d8a78873c6b5b724b36a1c517153fcd3626302a8bc5a58f22fd936d9c7ed13
```

To change an asset, edit the file, then set its `sha256` (from `shasum -a 256 <file>`) and `bytes` in `manifest.json`.

`AssetStore` keeps the parsed assets after the first load. With `--cache-off` it loads and checks them again for every frame. `cache_off_renders_the_same_bytes` compares the output with and without the flag for every scene and mode.

## Footprint

Measured on macOS arm64 with rustc 1.100.1, `cargo build --offline --release -p molly-core --bin molly-core`:

| Build | `target/release/molly-core` bytes |
| --- | --- |
| Before MME-9404 | 20,852,704 |
| With the renderer | 21,451,264 |
| Difference | +598,560 (+2.87%) |

The binary embeds 9,686 bytes of renderer data: 3,362 bytes of assets, the 628-byte manifest and the 5,696-byte sample stream. The budget for assets is 5 MB. The change adds no crate.

## Tests

```sh
cargo test --offline -p molly-core --test term_render
cargo test --offline -p molly-core --bin molly-core term_render
```

`crates/molly-core/tests/term_render.rs` runs the built binary. It pins the `plain` frame of each scene at 80 by 24 and the SHA-256 of the output of every scene in every mode, renders each scene at 20 by 6, 40 by 12, 80 by 24 and 160 by 40 and at sizes down to 0 by 0, and clips CJK text, combining marks, emoji, ZWJ sequences and flags at every width from 15 to 48 columns. Its width check uses its own table, not the renderer's. Other tests cover keys, pause and cancel, run states that follow events, bursts, asset digests, cache-off parity, replay and adapters. The unit tests in `crates/molly-core/src/term_render/` cover widths, the cell buffer, the snapshot, asset tampering, navigation and the scheduler.

The golden values sit between `BEGIN GOLDENS` and `END GOLDENS` in the test file. A change to a scene, a glyph or the sample stream changes them on purpose. Update them from the new output after reading the new frames.

## Limitations

- The width tables cover East Asian Wide and Fullwidth, `Emoji_Presentation` and common combining marks. Characters of ambiguous width, such as `…`, `■` and box drawing, count as one column. A terminal set to draw them wide will misalign.
- Clusters cover combining marks, ZWJ sequences, variation selectors, skin tone modifiers, flags and keycaps. They do not follow every rule of Unicode text segmentation (UAX #29), such as Indic conjuncts.
- `molly-core render` is headless. It prints one frame and exits, and keys come from `--keys`. Reading a live keyboard needs the terminal in raw mode, which the standard library does not provide and which this workspace cannot reach through `unsafe` code. An adapter or a terminal UI crate would be worth adding for that.
- An adapter has no timeout. An adapter that hangs holds the command.
- The code trace script is a built-in asset. An event log cannot supply one yet.
- A dependency cycle is drawn at a capped layer, not reported as a cycle.
