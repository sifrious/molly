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

`ticket-graph.json` commits only `scrubSet.sha256`: the SHA-256 of the map with sorted keys, as compact JSON. It also commits the entry count. If no map is found, or the map's hash differs, `--fetch` and `--import` stop with exit 2 before contacting Linear or writing a title. To change the list on purpose, edit your local map, put its new hash in `ticket-graph.json`, and pass the map to the other maintainers privately.

`--render` and `--check` read only the committed snapshot, which is already scrubbed, so they need no map.
