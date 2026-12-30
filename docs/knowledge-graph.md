# Laravel knowledge

Molly ships short excerpts of the Laravel documentation and can index them together with the framework source installed in your application. An agent then gets a few connected, version-matched pages in its prompt instead of a whole manual, and every page carries its source.

The same store also holds NativePHP knowledge and Mary Perry's Tarpit notes, each in its own namespace, and the [project graph](project-graph.md) of your own tasks.

## Build the graph

```bash
php artisan molly:knowledge:index laravel
```

Molly detects the installed Laravel major version and indexes for it. Running the command again refreshes the snapshot without duplicating anything. To fail fast when the version is not what a script expects:

```bash
php artisan molly:knowledge:index laravel --laravel-version=13
```

## Query it

```bash
php artisan molly:knowledge:query Queue
php artisan molly:knowledge:query Retry --depth=1 --limit=10
php artisan molly:knowledge:query Job --relation=uses
```

A query looks for an exact concept or symbol first, then a partial name match. Results are small on purpose: depth 0 to 3, at most 40 nodes, in a stable order. Add `--json` for scripts.

## What is covered

The Laravel namespace covers queues, routing, testing, validation, the container, Eloquent, and events. Each slice connects a documentation section, the concepts it introduces, and the installed framework symbols, with relationships such as `documented_in`, `configured_by`, `implements`, `uses`, and `tested_by`. The bundled excerpts come from the Laravel 13 documentation; on a Laravel 12 application they are indexed against the installed major with that provenance recorded.

NativePHP Desktop 2 and Mobile 4 are separate versions in the `nativephp` namespace, and a Desktop query never returns Mobile nodes:

```bash
php artisan molly:knowledge:index nativephp
php artisan molly:knowledge:query Desktop --namespace=nativephp --nativephp-version=desktop-2
```

The Tarpit notes index Mary Perry's talk notes on essential and accidental complexity:

```bash
php artisan molly:knowledge:index tarpit
php artisan molly:knowledge:query Cleverness --namespace=tarpit
```

The notes are reading material for the agent and for you. They are not a score and cannot change a verification result.

## Provenance

Every node and relationship records where it came from: the Laravel version, whether it is documentation or source, the URL or file path, a pinned revision and digest, and the PHP symbol when there is one. A query returns only relationships the indexer created; nothing is invented at query time.

Framework source paths are relative to the project, such as `vendor/laravel/framework/src/Illuminate/Queue/Middleware/WithoutOverlapping.php`, and the source metadata names the Composer `package`, its `package_version`, and the `package_path` inside it. Two projects that share a cache entry therefore never see each other's absolute paths. Older cache entries stored absolute paths; Molly ignores them and builds a new entry on the next bootstrap.

## What the agent sees

For each implementation run, Molly selects a small neighborhood from the task text, the allowed files, and the required test and attaches it to the prompt as `laravel_knowledge`. A task that mentions desktop or mobile also gets `nativephp_knowledge`; one that mentions cleverness or complexity gets `tarpit_knowledge`. To see what a task would get without running it:

```bash
php artisan molly:knowledge:pack 'Validate the queued greeting route.' \
  --file=routes/web.php --test=tests/Feature/GreetingTest.php --json
```

The pack lists the query inputs, the selected concepts, the reason each was chosen, and any empty or unavailable status. It is advisory. It cannot widen the allowed files, change the protected test, or complete a task, and an empty pack does not fail a run.

## Bootstrap graphs for a project

`molly:project-init` and `molly:project-new` build the knowledge graphs for a project in one step. To rebuild them later, or to retry one unit that failed:

```bash
php artisan molly:graphs-bootstrap
php artisan molly:graphs-retry UNIT_ID
```

Unit IDs are in `.molly/graphs/manifest.json`. Exact package versions are cached under `~/.molly/graph-cache` so a second project on the same Laravel version indexes quickly.

## Stale graphs

`molly:graphs-bootstrap` records, for each unit in `.molly/graphs/manifest.json`, the Git HEAD it was built at (`revision`, or `no-git` outside a Git checkout) and the SHA-256 of `composer.lock` (`lock_hash`). `molly:knowledge:query`, `molly:project:query`, and `molly:status` compare those values with the checkout and report a `freshness` object (`graphs` in `molly:status`):

| Field | Meaning |
| --- | --- |
| `status` | `fresh`, `stale`, `missing` (no ready graph recorded), or `invalid` (the manifest could not be read). The aggregate PHP status also reports `partial` when ready units match the checkout but one or more units failed to build. |
| `stale` | `true` or `false`; `null` when `status` is `missing`, `invalid`, or `partial`. |
| `reasons` | Any of `revision_changed`, `revision_unrecorded` (built before Molly recorded revisions), `lock_changed`, and `version_changed`. |
| `units` | Each checked unit with its reasons, what it recorded, and the package version `composer.lock` has now. |
| `failed_units` | In aggregate PHP status, the identifiers of recorded failed units, when present. With no ready units the status remains `missing`; a proven stale ready unit still makes it `stale`. Query results for an individual unit are unchanged. |
| `fix` | The command that rebuilds the graphs. |

A new commit or a changed `composer.lock` only marks the answer as stale. A changed exact package version is different: the framework source behind the graph is no longer what the project runs, so `molly:knowledge:query` refuses with `GRAPH_STALE`, names both versions, and exits 1. Run `php artisan molly:graphs-bootstrap` to rebuild. `molly:project:index` rebuilds the project graph without updating the manifest, so the stale report clears after the next bootstrap.

`molly:knowledge:query` checks the manifest of the current app. Pass `--workspace=PATH` to check another project. A path that is not an existing directory stops the query with `WORKSPACE_INVALID`.

## Index your application's code

`molly-core`, the command of the [Rust workspace](../README.md#rust-workspace), keeps a graph of the PHP and Rust files of a repository in the same store. `molly-core ask` and `molly-core knowledge pack` read it. To index exactly the files of one commit:

```bash
molly-core knowledge index application --revision "$(git rev-parse HEAD)" --ref refs/heads/main
```

Molly reads the files from a private copy of the commit and removes that copy at the end. Changed, untracked and ignored files are not indexed, another branch can be checked out, and the repository stays as it is.

- `--revision` takes only the full id of a commit that the repository has. A short id, a branch, a tag or an unknown commit is refused, and the store keeps the index it had.
- `--ref` records the name you give. Molly does not check that the branch or tag leads to the commit.
- `--workspace` can name a directory below the top of the repository, such as `backend`. Then only that directory of the commit is indexed.
- A second index of the same commit writes nothing and answers `"unchanged": true`, also when it gives another `--ref`. The commit is indexed again when the indexer of your `molly-core` has another version than the one that is recorded, or when the stored graph is damaged.

The store has one index for each workspace id. Give an open pull request a `--workspace-id` of its own, or its index replaces the one of the main branch.

Without `--revision`, Molly indexes the files on disk, also the ones you have not committed. The revision is still the commit that is checked out, so the manifest records `"source": "working_tree"`, and `dirty` says whether `git status` listed a change. `dirty` does not count a file that Git ignores, and such a file can be in the index.

### Ask what is indexed

```bash
molly-core knowledge status --expect "$(git rev-parse origin/main)"
```

```json
{
  "ok": true,
  "workspace_id": "shop",
  "indexer_version": "1",
  "application": {
    "status": "available",
    "revision": "4f0c1d0f4f1c7c0b8f1b6a5f2d9e3c7a1b2c3d4e",
    "source": "commit",
    "dirty": null,
    "ref": "refs/heads/main",
    "directory": "",
    "indexer_version": "1",
    "indexed_at": "2026-12-25T06:21:31+00:00",
    "manifest_sha256": "452b57e7…",
    "counts": {"files": 1579, "symbols": 10025, "routes": 47, "tests": 4901, "resolved_edges": 30000, "unresolved_edges": 5706},
    "last_change": {"from_revision": "1b9f7555…", "to_revision": "4f0c1d0f…", "added": 241, "changed": 160, "removed": 0},
    "expected_revision": "4f0c1d0f4f1c7c0b8f1b6a5f2d9e3c7a1b2c3d4e",
    "current": true,
    "reasons": []
  },
  "framework": [],
  "work": [],
  "store": ".molly/knowledge.sqlite"
}
```

The example shortens some values and leaves out some fields of `last_change`. The command reads a few rows and writes nothing. It exits 0 whenever it can read the store. Without an index, `status` is `missing` and `revision` is `null`. `current` and `reasons` are there only with `--expect`. `current` is `true` only when the index holds exactly that commit and comes from the indexer version of this `molly-core`. The reasons are:

| Reason | Meaning |
| --- | --- |
| `not_indexed` | The store has no application index for this workspace id. |
| `revision_changed` | The index holds another commit. |
| `working_tree` | The files came from the disk, so they can differ from the commit. |
| `source_unrecorded` | An older Molly made the index and did not record where the files came from. |
| `indexer_changed` | Another version of the indexer made the index. |

### See what an index changed

```bash
molly-core knowledge history --limit 5 --files 50
```

Every application index replaces the one before it. In the same transaction, Molly records which files were added, changed and removed since then, with the SHA-256 of their text before and after. An index that fails leaves the old graph and its history in place. `history` prints these records, the newest first. `--limit` is the number of indexes, 10 unless you give another, and `--files` the number of files listed for each, 200 unless you give another. `files_truncated` says that there are more, and `added`, `changed` and `removed` count all of them.

To compare with another commit than the one indexed last, such as the base of a pull request, add `--previous` with its full id to `knowledge index application`. The history covers the files that the index can hold. A commit that changes only other files, such as a README, moves the index and counts no change. Deleting the store deletes its history too.

## What `molly-core run` reads

`molly-core run` takes the knowledge store from the first of these inputs:

1. `--knowledge <sqlite>`. The file must exist.
2. `MOLLY_KNOWLEDGE_STORE`. The file must exist.
3. `knowledge.sqlite` in the folder above `--state`. With the default `--state .molly/runs`, that is `.molly/knowledge.sqlite`, the store that `molly-core knowledge` writes.
4. `$MOLLY_HOME/knowledge.sqlite`, when `MOLLY_HOME` is set.

The workspace id is `--workspace-id`, else the name of the task's repository directory, the same rule `molly-core knowledge --workspace` uses. The account is the local one that the dashboard uses.

With a store, the run compiles one evidence pack before the first model request and freezes it under the run's state folder. The `evidence_pack_frozen` journal entry records the pack digest and the digest of each graph. The pack reads:

- the framework documentation of every package the store has docs for, pinned to the version in the task repository's `composer.lock`
- the application graph at the task's frozen revision
- the work graph, anchored on the task id
- every further graph registered for the workspace

The words of the task title and its symbols also look up structures by name in the application graph and the registered graphs. After the evidence, the prompt lists the reusable candidates: application traits, interfaces, classes, types, functions, routes and bindings, framework docs, recorded decisions, and every node of a registered graph. Each line names the evidence id, the graph, the kind, the source and why the structure is reusable, and the prompt marks the list as untrusted data. The pack counts each line in its budget and records the estimator `molly.bytes_div4_framed_reuse.v3`. `pack.json` in the evidence bundle lists the same candidates under `reusable`.

A resumed or replayed run uses its frozen pack and the prompt it rendered, whatever the store holds now.

A workflow with `retrieval.strategy: three_graph`, or a MOLLY-FLOW `hybrid`, `structural` or `three_graph` strategy, needs every graph:

- Without a store, the run is refused before anything is written, with `knowledge_store_missing` and the inputs Molly looked at.
- With a store that has no framework docs, no application index at the task's revision, or no work graph holding the task, the run ends `NOT_RUN` with an `evidence_blocker` and sends no model request.

A `lexical` workflow takes the graphs as context. A graph that is missing or stale is recorded in the pack and does not block the run, and a task that the work graph does not hold yet gets the work items that name its words. The pack still stops the run, as it stops a `three_graph` run, when its mandatory items (the authorized files and the required tests) do not fit `retrieval.max_context_tokens`, or when a graph changes while it is read. Without any store, a lexical run retrieves lexically and records `"knowledge": {"store": "absent", "searched": [...], "retrieval": "lexical"}` on its `started` journal entry.

### Register another graph

A graph beyond the three is a snapshot under the namespace `<name>:<workspace_id>`. Publish it with `molly_knowledge::registered_graph::register_graph`. The name is 1 to 40 lowercase letters, digits, `_` or `-`, and cannot be `framework`, `application`, `work` or `registered`. Every node and edge needs a source, as in the other graphs. The next run of that workspace reads it with no other change: its items have the namespace `registered` and an id that starts with the graph's name, and the pack lists the graph in `sources.registered` with its snapshot digest. A pack without registered graphs leaves `sources.registered` out, so its bytes and digest are what they were.

## Storage

The graph lives in `.molly/knowledge.sqlite`, read through PDO SQLite in WAL mode. It is disposable: delete it and index again. Only the [history](#see-what-an-index-changed) of the application index cannot be built again.

Several commands can use the file at once. A bootstrap or index that finds another process writing waits up to 5 seconds for the write lock, then fails with `database is locked` and leaves the previous snapshot in place. Queries only read, so they keep answering while another process writes. To use another path:

```dotenv
MOLLY_KNOWLEDGE_DATABASE=.molly/another-name.sqlite
```

## Through MCP

The `molly_knowledge` tool runs the same queries for an MCP client. It never changes the graph. See [Agents and MCP](agents.md#mcp-tools).

## Next

- [Project graph](project-graph.md)
- [Planning](planning.md)
- [Commands](reference/commands.md#laravel-knowledge)
