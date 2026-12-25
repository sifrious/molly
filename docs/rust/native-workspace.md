# Native workspace (MME-9403)

`molly-core workspace` runs named terminals, tasks and services on real POSIX pseudo-terminals. They keep running when no client is attached. One local authority process owns a state directory and every process started in it. Clients talk to it over a Unix socket in that directory. Nothing listens on a network port, and the workspace needs no account or hosted service.

The code is in `crates/molly-core/src/workspace/`. It runs on macOS and Linux.

## Start a workspace

Start the authority, then start sessions through it:

```sh
cargo build -p molly-core
STATE=.molly/workspace

./target/debug/molly-core workspace daemon --state "$STATE" &

./target/debug/molly-core workspace start --state "$STATE" --name shell -- /bin/sh
./target/debug/molly-core workspace input --state "$STATE" --name shell --data $'stty size\n'
./target/debug/molly-core workspace attach --state "$STATE" --name shell --snapshot
```

`workspace daemon` prints one line once it listens, then runs until `workspace shutdown`. A second `workspace daemon` for the same directory exits with code 1 and `authority_running`.

## Commands

Every command takes `--state <dir>`. Every command but `daemon` also takes `--token <token>` and `--json`. Without `--token`, the client reads `<dir>/auth.token`. With `--json`, the command prints the authority's JSON answer on stdout. Without it, a short sentence goes to stdout, or `<error>: <message>` to stderr.

| Command | What it does |
| --- | --- |
| `daemon` | Runs the authority for the state directory. |
| `start --name <name> [--kind terminal\|task\|service] [--cwd <dir>] [--worktree <dir>] [--cols <n>] [--rows <n>] [--max-scrollback-bytes <n>] [--ready-pattern <text>] [--ready-timeout-ms <n>] [--depends-on <name>]... -- <command> [args...]` | Starts a session. `--kind` defaults to `terminal`, and `--cwd` defaults to `--worktree`, then to the client's directory. With `--ready-pattern`, the command waits until that text appears in the output. |
| `attach --name <name> [--snapshot] [--follow-ms <n>]` | Prints the retained output, then for `--follow-ms` milliseconds the new output as it arrives. The viewer can leave at any time. |
| `input --name <name> --data <text>` | Writes the bytes to the terminal, as if typed. Include the newline, for example with `$'pwd\n'`. |
| `resize --name <name> --cols <n> --rows <n>` | Sets the window size with `TIOCSWINSZ` and sends `SIGWINCH` to the process group. |
| `signal --name <name> --signal INT\|TERM\|KILL` | Sends the signal to the session's process group. |
| `restart --name <name> [--ready-timeout-ms <n>]` | Stops the process group, checks that it is gone, and starts the same command again under a new `instance_id`. |
| `cancel --name <name>` | Stops the process group and checks that it is gone. |
| `status [--name <name>]` | Shows the authority and one session or all of them. |
| `journal [--name <name>]` | Shows the journal, or the events of one session. |
| `shutdown` | Cancels every running session, then stops the authority. |

A command exits with 0 when the authority did what was asked, 1 when it refused or no authority answered, and 2 for a usage error. `workspace daemon` exits with 1 when it cannot start.

## Sessions

Each session runs on its own pseudo-terminal pair from `openpty`. The child calls `setsid` and takes the terminal as its controlling terminal with `TIOCSCTTY`, so its process id is also its process group id and session id. Standard input, output and error are the terminal. The session gets `PWD` set to its directory, and `TERM=xterm-256color` when the authority has no `TERM`. Otherwise it inherits the authority's environment.

`status` reports these fields for each session:

| Field | Meaning |
| --- | --- |
| `kind` | `terminal`, `task` or `service`. |
| `state` | See the next table. |
| `pid`, `pgid`, `instance_id` | The current process. A restart gives a new `pid` and `instance_id`, and sets `previous_instance_id`. |
| `exit_code`, `exit_signal` | How the last process ended, from `waitpid`. |
| `scrollback` | `capacity_bytes`, `retained_bytes`, `dropped_bytes` and `total_bytes`. |
| `window` | The size the kernel holds for the terminal, read back with `TIOCGWINSZ`. |
| `live` | Whether this authority has a running process for the session. |

| State | Meaning |
| --- | --- |
| `starting` | Running, and waiting for its readiness pattern. |
| `running` | Running, with no readiness pattern. |
| `ready` | Its readiness pattern appeared in the output. |
| `stopping` | A cancel, restart or shutdown is stopping its process group. |
| `exited` | Its process ended on its own or after `workspace signal`. |
| `failed` | It could not start, ended before its readiness pattern appeared, or the pattern did not appear within `--ready-timeout-ms`. The authority stops the process group in the last case. |
| `canceled` | `cancel` or `shutdown` stopped it. |
| `stale` | An earlier authority recorded it as running, and that authority is gone. |

A session name can be used again once its session has ended. The new session replaces the old record.

### Stop and reap

`cancel`, `restart`, `shutdown` and a readiness timeout stop a session the same way:

1. The authority sends `SIGTERM` to the process group (`kill(-pgid, SIGTERM)`) and to every process whose session id is the session's.
2. It waits up to 500 ms for them to end, then sends `SIGKILL` the same way.
3. A thread of the authority reaps the leader with `waitpid`.
4. The stop counts as done only when `kill(-pgid, 0)` answers `ESRCH` and no process is left in the session. Otherwise `cancel` and `restart` answer `reap_failed`, and `restart` starts no new process.

The session-id step matters for interactive shells. They put background jobs in process groups of their own, which `kill(-pgid, ...)` does not reach. An interactive shell also ignores `SIGTERM`, so canceling a `terminal` session usually ends with `SIGKILL`. The answer says so in `escalated_to_kill`.

When a session's leader ends on its own, the authority stops whatever is left of its process group and session the same way before it records `exited`.

### Readiness and restart

With `--ready-pattern <text>`, a session starts in `starting` and moves to `ready` once the text appears in its output, even when a read splits it. `start` and `restart` wait up to `--ready-timeout-ms` (default 10000) for it. A restart keeps the name, command, directory, window size and readiness pattern, and keeps the scrollback.

### Dependencies

`--depends-on <name>`, repeated, makes a start wait for other sessions. Before it starts anything, the authority:

1. Refuses a dependency cycle with `dependency_cycle` and the path, for example `db -> api -> db`. A session that depends on itself is a cycle.
2. Refuses a dependency with no session as `dependency_missing`.
3. Waits up to `--ready-timeout-ms` for every dependency to be `ready`, or `running` when it has no readiness pattern. A dependency that has ended answers `dependency_failed` at once. One that is still starting when the time runs out answers `dependency_timeout`.

The journal records `session_waiting` when the wait begins.

### Worktree locks

`--worktree <dir>` locks the canonical path of the directory for the session. The authority refuses a second session on the same worktree, under any spelling of the path, with `worktree_locked` and the name, pid and instance of the holder, and journals `worktree_lock_rejected`. The lock is held in the authority and as a `flock` on `<state>/worktree-locks/<sha256 of the path>.lock`, which names the holder. The authority releases it when the session ends or is canceled, and keeps it through a restart. Sessions in different worktrees do not wait for each other.

## Scrollback

Each session keeps its newest output in a ring of `--max-scrollback-bytes` bytes: 65536 by default, at least 256 and at most 16 MiB. The ring drops the oldest bytes and counts them in `dropped_bytes`. `retained_bytes` never exceeds `capacity_bytes`, and `retained_bytes + dropped_bytes` equals `total_bytes`.

Once bytes have been dropped, a snapshot leaves out the first line, which the cut has shortened. `attach --follow-ms` sends whole lines only, plus what is left when it ends. Both rules keep a secret from being split into pieces that the redactor would not recognize.

## State directory

| File | What it holds |
| --- | --- |
| `authority.lock` | The authority's exclusive `flock`. The kernel releases it when the authority process ends, even after `SIGKILL`. |
| `authority.json` | The authority's `pid`, `instance_id`, `started_at_ms` and socket. Removed on shutdown. |
| `auth.token` | 32 random bytes from `/dev/urandom` in hex. The authority keeps an existing valid token. |
| `workspace.sock` | The Unix socket. |
| `sessions.json` | Every session record, rewritten on each change. |
| `journal.jsonl` | The journal, appended to and never rewritten. |
| `worktree-locks/` | One lock file per locked worktree. |

The authority makes the directory `0700` and every file `0600`.

## Security and privacy

- Every request carries the token. The authority compares it before it reads anything else in the request. A missing or wrong token gets `unauthorized`, and the journal records `unauthorized_attach` with the operation and `missing` or `invalid`, never the token. A refused `input` never reaches the terminal.
- `--token` puts the token in the process list. Leave it out to have the client read `auth.token`.
- The authority redacts output with `molly-redaction` before it sends a snapshot or followed output, and redacts every journal event before it writes it. The redactor knows the secrets in the authority's environment, the secret shapes the crate matches, and the workspace token.
- `sessions.json` and the journal hold the redacted command. Input is journaled as a byte count, never as text.
- There is no remote access. The only listener is the Unix socket, and no option opens another.

## Stale records

The authority never reports a process it did not start as live.

- When no authority answers and `authority.json` names one that no longer holds `authority.lock`, the client refuses with `stale_authority`. The message names the recorded pid and says whether that pid now belongs to another process. The client journals `stale_pid_rejected` with `"source": "client"`.
- A new authority journals `stale_pid_rejected` for the old `authority.json`. It marks every session that `sessions.json` records as `starting`, `running`, `ready` or `stopping` as `stale`, with a `reason`, and journals each one. A stale session refuses `input`, `attach`, `restart` and `cancel` with `session_stale`. Starting a new session under the same name replaces it.
- A `sessions.json` that is not valid stops the authority from starting. Move the file away to start fresh.

If the authority is killed, its side of every terminal closes. The kernel then sends `SIGHUP` to each session leader, which usually ends the session. The new authority does not adopt or signal those processes. The pid may already belong to another process.

## Journal events

| Event | When |
| --- | --- |
| `authority_started`, `authority_stopped` | The authority starts listening, or stops after `shutdown`. |
| `session_started` | A process starts, on `start` or `restart`. |
| `session_waiting` | A start begins waiting for its dependencies. |
| `session_ready` | The readiness pattern appeared. |
| `session_input`, `session_resized`, `session_signaled` | After `input`, `resize` and `signal`. |
| `session_restarted` | After a restart, with the previous `pid`, `pgid` and `instance_id`, and whether they were reaped. |
| `session_canceled`, `session_exited`, `session_failed` | A process ended. Each records `exit_code`, `exit_signal`, `descendants_reaped` and `worktree_released`. |
| `client_attached`, `client_detached` | A viewer attaches or leaves. `reason` is `snapshot`, `follow_elapsed`, `session_ended` or `peer_closed`. |
| `unauthorized_attach` | A request had no token or the wrong one. |
| `stale_pid_rejected` | A stale authority or session record was found. |
| `worktree_lock_rejected` | A start was refused because its worktree is locked. |

## Verification

The integration tests start real authorities, sessions on real pseudo-terminals and real Unix sockets. Each test uses its own temporary state directory. When a test ends, even by a failed assertion, the test shuts its authority down, kills any process group the authority still records as live, and removes the directory. Waits poll with a 15 second limit; no test sleeps for a fixed time.

```sh
cargo test --offline -p molly-core --test 'workspace_*'
```

| File | What it proves |
| --- | --- |
| `crates/molly-core/tests/workspace_terminal_attach.rs` | A `/bin/sh` terminal reports its directory and `stty size`, reports `37 111` after a resize to 111 by 37, survives a viewer that leaves and one that is killed, and keeps its directory and bounded output. |
| `crates/molly-core/tests/workspace_service_restart.rs` | A service with a background child is `ready`, stays `ready` across viewers, and restarts with a new `pid` and `instance_id`. The old leader and the old child are both gone, and the new process is `ready` again. A dependent waits for its dependency to be `ready`. Missing, failed and cyclic dependencies are refused. |
| `crates/molly-core/tests/workspace_parallel_workers.rs` | Two workers in two worktrees have separate output. Canceling one reaps its process group. The other then exits with code 0 and all 200 of its lines, in order. |
| `crates/molly-core/tests/workspace_negative_controls.rs` | A seeded dead pid is rejected as `stale_authority`, and its session as `stale`. Wrong and missing tokens are refused, journaled, and their input never reaches the terminal. The token and a GitHub-shaped token are redacted. A 2048-byte scrollback stays within its cap after more than 16 KiB of output and keeps the newest line. Cancel and `SIGTERM` reap nested descendants, including a background job of an interactive shell. A second session on a locked worktree is refused until the first ends. |

`crates/molly-core/src/workspace/scrollback.rs` and `graph.rs` have unit tests for the ring and for cycle detection.

## Unsafe code

The workspace forbids unsafe code. `molly-core` denies it instead, and only `crates/molly-core/src/workspace/pty_posix.rs` allows it, the same arrangement as `crates/molly-verify/src/contain/darwin.rs`. That module declares the POSIX calls std does not wrap: `openpty`, `ioctl`, `fcntl`, `setsid`, `getsid`, `kill`, `flock`, `poll`, and on macOS `proc_listallpids`. Every `unsafe` block has a `SAFETY` comment, which `clippy::undocumented_unsafe_blocks` enforces. The module refuses to signal process 0 or 1, or groups 0 and 1, because `kill` reads those as this process's group or every process of the user. The workspace adds no crate.

## Limitations

- Only macOS and Linux are supported. The `ioctl` request numbers are the ones of those two systems. Linux links `openpty` from `libutil`. The tests have run on macOS only.
- A process that calls `setsid` itself leaves the session, and a cancel does not find it.
- Scrollback lives in the authority's memory. A new authority shows stale sessions with no output.
- The readiness pattern is plain text, matched against raw terminal output. Escape sequences in the middle of the text hide it.
- `input` sends text as given and interprets no escapes. A child that never reads its terminal can make an `input` request wait.
- The authority does not handle `SIGTERM` itself. Use `workspace shutdown` to stop sessions in order.

The capability inventory behind this work is the [native workspace parity ledger](../native-workspace/README.md).
