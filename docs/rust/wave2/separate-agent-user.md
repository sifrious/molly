# Agents as a separate macOS user

On 2026-12-21 the owner chose to run agents as a separate, unprivileged macOS user (the last option under "Needs Mary" in [R5's decisions](../wave1/decisions/r5.md)). That user does not exist yet, and `molly-gate` checks none of what follows. Until it exists, the human-gate person check (`Person::confirm`) is an honest-agent control: it stops the run loop, a provider, molly-mcp and an agent acting in good faith, and it does not stop a same-user process that sets out to forge a decision or land a change.

In this note, "the person" is Mary's macOS account and "the agent user" is the new account that agent sessions run as.

## What `molly-gate` must check once the user exists

None of this is built.

1. **Every process in the approving chain runs as the person's uid.** `Person::confirm` already reads the whole ancestry with `ps` (`person.rs` `ancestry`), and each `Ancestor` carries its `uid`. The new rule: every process from `molly-gate` up to, but not including, `launchd` must have the person's uid, apart from `/usr/bin/login`, which may be root as today. Any process of the agent user's uid anywhere in the chain refuses. So does an unknown uid or a `ps` failure (`ANCESTRY_UNKNOWN`, as now). The person's uid is the real uid of the `molly-gate` process, and it must not be the agent user's uid: `molly-gate` refuses all writing commands, `approve-and-land` included, when it runs as the agent user.
2. **The gate home and every file in it belong to the person.** `~/.molly/gate` itself, `decisions.jsonl`, `head`, `settings.json`, `decisions.lock`, and every file under `snapshots/` and the JUnit folder: owned by the person's uid, not writable by group or other, and no ACL that grants the agent user write. Every component of the path up to and including the home folder must also be owned by the person or root and not writable by group or other, so the agent user cannot swap a folder. Today `log.rs` checks that the gate folder is closed to group and other (`check_dir`) and that the log, `head`, `settings.json` and each snapshot read is a regular file with one link, owned by the gate folder's owner, with no group or other write (`check_file`). Missing: comparing that owner with the person's uid rather than trusting whoever owns the folder, the path components above the folder, ACLs, the JUnit files and the lock file.
3. **The binary cannot be replaced by the agent user.** `molly-gate` (and `molly-core`, which calls the gate) live in a folder owned by the person or root, not writable by group or other, on a path whose every component is the same, for example `/usr/local/libexec/molly/` owned by root. Not `~/.cargo/bin` (where `cargo install` puts it today) if the agent user can write there, and never in a worktree or `target/` folder. At start, `molly-gate` checks its own executable path (`std::env::current_exe`) against that rule and refuses a writing command when it fails.
4. **The landing repository.** `approve-and-land` runs git as the person. Before landing it must check that the git folder (`.git`, the common folder, `config`, the hooks folder) is owned by the person and not writable by the agent user. Otherwise the agent user can change the configuration between the approval snapshot and `update-ref`.

## What Merry must do

- Start every agent session (Claude Code, Codex, Dispatch sessions, `merry:mcp` for an agent, molly-mcp for an agent) as the agent user, for example through a launchd agent in that user's domain or `sudo -u <agent user>` with a `sudoers` line that allows only those programs.
- Never give the agent user a path into the person's gate home, the person's `~/.molly`, the person's keychain, or the folder that holds the person's `molly-gate` and `molly-core` binaries. Do not add the agent user to a group that can write any of them.
- Keep these as the person: Merry's web server and queue workers that show asks, the terminal where `molly-gate lock-test`, `approve`, `decide`, `project-decision` and `approve-and-land` run, and any process that reads the decisions log for a decision (`molly-gate check`, `show`, `audit`).
- Name the agent identity from the session it started (owner decision 15, `MERRY_MCP_AGENT`), not from what the session says.

## What stays open

- **Files the agent can write that the person later runs.** A shared worktree's `vendor/bin/pest`, `composer.json` scripts, `Makefile`, `.envrc`, git hooks in a repository both users write, or a script in a shared folder: when the person runs one, it runs as the person, and it can call `molly-gate` or answer its prompt. The separate user moves this attack to phishing; it does not remove it.
- **Shared worktrees.** A repository both users write needs group permissions. The agent user can then change the work tree, the index and `.git/config` at any time. The approval snapshot catches changes made after approval, but not a change the person approves without reading it. The git tricks the R5 reviews used (B6) remain possible for the agent user in such a repository.
- **The person's own shell configuration.** If the agent user can write `~/.zshrc`, Ghostty's configuration or anything the person's terminal loads, the uid rule is bypassed. Those files must stay the person's only.
- **Root.** The agent user must not be an administrator and must have no `sudo` rights beyond the ones Merry needs to start it.
