# Linear ticket graph

`ticket-graph.php` regenerates `docs/rust/ticket-graph.md` and its snapshot from Linear. Linear stays the source of truth. Nothing here runs in CI.

```sh
LINEAR_API_KEY=... php scripts/linear/ticket-graph.php --fetch   # read Linear, rewrite the snapshot and the map
php scripts/linear/ticket-graph.php --import issues.json --date <iso>
php scripts/linear/ticket-graph.php --render                     # map from the committed snapshot
php scripts/linear/ticket-graph.php --check                      # exit 1 when the map is stale
```

## The scrub map is local only

This repository is public. Some Linear titles name products that are not public, so `--fetch` and `--import` replace those names before anything is written. The replacement map is **never committed**. It is a JSON object of `"private name": "replacement"`, read from the first of these that exists:

1. the file named by `MOLLY_LINEAR_SCRUB`;
2. `scripts/linear/linear-scrub.local.json` (gitignored);
3. `~/.config/molly/linear-scrub.json`.

Nothing about the map is committed: not the names, not a hash and not the entry count. The names are easy to guess, so a public hash would let anyone confirm a guess. Pass the map to the other maintainers privately.

`--fetch` and `--import` stop with exit 2 before contacting Linear or writing a title when no map is found, or when the map is not a non-empty JSON object. After replacing names, they check every title and URL again, ignoring case. If a listed name is still there, for example in a spelling the map does not list, they stop with exit 2 and write nothing. The message names the ticket, not the private name.

`--render` and `--check` read only the committed snapshot, which is already scrubbed, so they need no map.
