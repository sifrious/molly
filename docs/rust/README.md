# Molly Rust notes

For maintainers. These pages describe the standalone Rust loop and the rebuild tickets. Nothing here is needed to use Molly from Laravel.

- [Rebuild plan](rebuild-plan.md)
- [Ticket graph](ticket-graph.md)
- [December 6 handoff](handoff-2026-12-06.md)
- [How the verifier contains the commands of a task](verifier-isolation.md)
- [Local durable execution](durable-local.md)
- [The run journal](command-journal.md), the authoritative record of a `molly-core run`
- [Choosing providers with `MOLLY_PROVIDERS`](provider-allow-list.md), for a Claude-only or local-only `molly-core run` and the Molly env file
- [Molly first](../operating/molly-first.md), the operating procedure for routing a change through `molly-core run`

Milestone 1 evidence lives under `evidence/`.
