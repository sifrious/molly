# R2 to R6: the attempt history the router reads

`molly_route::Attempts` is the `attempt` object of `route.schema.json`: `{number, previous: [{attempt, run_id, tier, outcome, fingerprint}]}`. Please expose R6's ledger in exactly that shape (a function returning it, or `--history <file>` JSON for the `molly-route` binary). `number` counts across runs of the task. The router derives `fails_by_tier` (previous attempts with outcome `FAIL`) and `same_fingerprint_count` itself.

The ladder only works if the loop returns to routing after a FAIL (`retry_to`, `when`), which README assigns to R6.
