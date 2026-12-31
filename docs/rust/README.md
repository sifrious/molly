# Molly Rust notes

For maintainers. These pages describe the standalone Rust loop and the rebuild tickets. Nothing here is needed to use Molly from Laravel.

- [Rebuild plan](rebuild-plan.md)
- [Ticket graph](ticket-graph.md)
- [December 6 handoff](handoff-2026-12-06.md)
- [How the verifier contains the commands of a task](verifier-isolation.md)
- [What a run checks before the model is asked](preflight.md): the seven checks, their codes, linked Composer packages and the `NOT_RUN` that a failed check leaves
- [Local durable execution](durable-local.md)
- [Molly ticket runs as durable workflows](durable-ticket-workflows.md)
- [Clever probes in Rust](clever-probes.md), the `molly-core clever scan` command and its PHP parity checks
- [Ask parity](ask-parity.md): the three cited Laravel investigations through `molly-core ask` and `molly_engineering_check`, the PHP graph reader, the capability matrix and the negative controls
- [The run journal](command-journal.md), the authoritative record of a `molly-core run`
- [Atomic tasks](atomic-tasks.md): RED, the test lock, recovery, and the standalone coverage suite
- [Single-dispatch workflows](workflow-dispatch.md): `molly.atomic-workflow.v1`, consent at the human boundary, and the workflow receipt
- [Native workspace](native-workspace.md): `molly-core workspace`, named terminals, tasks and services on real pseudo-terminals under one local authority
- [Terminal renderer](terminal-renderer.md): `molly-core render`, its three scenes and five modes, and the native backend that needs no Node
- [The demo task and the Bloom contract](demo-and-bloom-contract.md): `molly-core demo` and `molly-core bloom-contract`, the Rust counterparts of `molly:demo` and `molly:bloom-contract`, and the `molly-bloom` contract port
- [The Swarf comment handoff](swarf-handoff.md): `molly-core swarf-handoff`, its intake and verification gates, the lifecycle of a stored run, and `verify-bundle`
- [A command bus from the initial prompt to the completed ticket](../decisions/2026-12-30-command-bus-from-prompt-to-completed-ticket.md): the architecture decision that every ticket moves only through one command bus
- [The loop records and the facilitator](loop.md): `crates/molly-loop`, the records of each step, the journal, and the `molly-loop` commands
- [Molly first](../operating/molly-first.md), the operating procedure for routing a change through `molly-core run`

Milestone 1 evidence lives under `evidence/`.
