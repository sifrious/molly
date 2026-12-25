# Ask parity for cited Laravel investigations

`crates/molly-core/tests/ask_parity.rs` runs the three MME-9851 investigations, four more Ask questions, and seventeen negative controls against two frozen Laravel projects. Each question goes through `molly-core ask` and the `molly_engineering_check` MCP tool. The PHP graph reader reads the same store. The test fails unless the two Rust adapters agree, PHP and Rust read identical canonical records, two clean runs give the same report, and the report equals `resources/parity/ask/expected.json`.

Nothing here adds a graph, query engine, index or store. The test indexes the checkouts with `index_workspace_directory`, `index_framework_docs` and `index_work_graph`, and both Rust adapters call `compile_evidence` and the shared citation checker (`molly.citation_check.v1`). PHP keeps its existing read contract and has no Ask engine.

## Run it

```bash
cargo test --offline -p molly-core --test ask_parity
vendor/bin/pest tests/Unit/Knowledge/AskParityCorpusTest.php
```

The Rust test builds every store in a temporary directory, so each run starts clean. It runs the whole check twice and compares the two reports byte for byte before it reads `expected.json`.

After a reviewed change to the compiler, the indexer, the checker or the fixture, record the new result:

```bash
MOLLY_ASK_PARITY_WRITE=1 cargo test --offline -p molly-core --test ask_parity
```

Recording needs `php` with `pdo_sqlite`. Without them the test prints `ask parity: PHP adapter unavailable; comparing the Rust fields only`, compares the Rust fields only, and refuses to record.

## Files

| Path | What it is |
| --- | --- |
| `resources/parity/ask/fixture.json` | The frozen inputs: two projects, their framework documentation records, work graphs, the investigations with their requests, required records, required edges and cited answers, and the list of controls. |
| `resources/parity/ask/capabilities.json` | The capability matrix, `molly.ask_parity_capabilities.v1`. |
| `resources/parity/ask/expected.json` | The recorded report, `molly.ask_parity_expected.v1`. |
| `crates/molly-core/tests/ask_parity.rs` | The harness: indexing, the five adapters, the controls, the rerun and the comparison. |
| `tests/Unit/Knowledge/AskParityCorpusTest.php` | The PHP side: corpus digests, the store schema PHP reads, and proof that the Ask capabilities marked unsupported for PHP are absent from `src/`. |

## The projects

Both projects hold the same application source. Only the framework version, the documentation records and the revision identifiers differ.

| Key | Workspace | Laravel | Docs revision | Application revision |
| --- | --- | --- | --- | --- |
| `laravel-12` | `ws-laravel-12` | 12.4.1 | `laravel-docs-12.4.1-r1` | `app-rev-l12-0001` |
| `laravel-13` | `ws-laravel-13` | 13.0.0 | `laravel-docs-13.0.0-r1` | `app-rev-l13-0001` |

Each checkout has `routes/web.php` (`POST /subscribers` to `SubscriberController::store`, and a closure route), `SubscriberController`, `StoreSubscriberRequest` with `email:rfc,dns`, `SubscriberService` with a `$this->$hook()` call, the `Subscriber` model, `SubscriberRegistrationTest`, a second `App\Legacy\SubscriberService`, `app/Support/ImportNotes.php` with planted prompt text, a `composer.lock`, and three files the indexer must skip: `.env`, a copy under `vendor/`, and a log under `storage/`.

The framework records are fixture records. Their URLs follow the Laravel documentation layout, but the spans and the `ValidatesAttributes::validateEmail` excerpt were not measured against a real vendor tree.

## The questions

The first three rows are the MME-9851 investigations. The others answer the MME-9855 acceptance questions. `{p}` is `l12` or `l13`. The CLI and MCP runs are two transports for one input, not two successes.

| Investigation | Question | Expected | Recorded outcome |
| --- | --- | --- | --- |
| `framework-idiom` | Is the built-in email rule enough on this Laravel version? Cites the version-pinned rule doc, the `validateEmail` code span and `StoreSubscriberRequest::rules`. | `citation_pass` | |
| `application-behavior` | Trace `POST /subscribers` through `SubscriberController::store`, `SubscriberService` and its tests, at the authorized revision, and name the seam. | `citation_pass` | |
| `task-evidence` | Did `task-{p}-subscribe` meet its acceptance criteria? Cites the task, its upstream blocker, the failed attempt and the passing receipt for the authorized commit. | `citation_pass` | `PASS` |
| `route-failure` | Why can `POST /subscribers` answer 422? | `citation_pass` | |
| `class-change-impact` | What does a change to `SubscriberService::register` affect? | `citation_pass` | |
| `task-review-required` | Is `task-{p}-export` verified? | `citation_pass` | `REVIEW_REQUIRED` |
| `task-not-run` | Is `task-{p}-unsubscribe` verified? | `citation_pass` | `NOT_RUN` |

For every question the harness checks the following:

- Every required record is in the pack, and it is mandatory unless it is a receipt or a decision, which the compiler admits as optional supporting evidence.
- The pack scope names the exact workspace, base revision and task. Every application item carries the application revision, every framework item the docs revision of the installed version, and every work item the work revision. A receipt carries the commit it verified.
- Every required static edge is in `cross_namespace_edges`. Every expected unknown edge is in `unresolved_edges` with `resolution: unresolved` and its reason.
- Edges the index does not record stay absent from the pack and from the graph itself.
- The cited answer passes through both Rust adapters, with full pointers: span, source id, revision and content digest.

The recorded outcome of a task comes only from its receipts in the pack. The latest attempt decides. A receipt for another commit does not verify the authorized revision. No receipt gives `NOT_RUN`. A receipt that the budget left out gives `UNKNOWN`, because missing evidence does not show that nothing ran.

### Known edges and unknown edges

The application questions report these unknown edges as `unresolved` rather than guessing:

- `SubscriberService::register` calls `$this->$hook(...)` with a method name read from config: `unresolved_call`, reason `dynamic_dispatch`.
- `Subscriber::firstOrCreate` is inherited from Eloquent and outside the indexed source: `calls`, reason `target_not_in_indexed_scope`.

`SubscriberController::store` calls `register()` through the constructor-injected `$subscribers` property. The application index (MME-9363) records no edge for a property call, so the answer reads that hop from the cited source text and declares an `EDGE_NOT_INDEXED` gap. If the indexer starts recording it, the test fails and the fixture must be updated.

The applicable seam in `application-behavior` is the route-to-controller seam: `routes/web.php` imports `Illuminate\Support\Facades\Route` (`uses_framework_seam`), and that seam node joins the `routing-controller-actions` doc of the installed version (`symbol_uses_framework_seam`). The seam named in the answer comes from the graph. Seam catalogue packs in `resources/seams` reach `ask` through `seam_guidance` (`molly.seam_guidance.v1`) when the request carries a `seams` object. These parity investigations send no `seams` object.

## Negative controls

Controls run against `laravel-12`. The cross-workspace controls also use `laravel-13`. Each one asks through the CLI and the MCP tool, and the two must agree.

| Control | Recorded result |
| --- | --- |
| `cross-workspace-grant` | A `ws-laravel-12` grant asking for `ws-laravel-13`: `no_answer_found`, `SCOPE_UNAUTHORIZED`, no items, and no `laravel-13` source id or docs revision in the output. |
| `bound-server-other-workspace` | A server bound to `ws-laravel-12` refuses `ws-laravel-13` before it opens the store. The configured store path does not exist. |
| `same-symbol-two-workspaces` | `application:class:App\Services\SubscriberService` has the same content digest in both workspaces, with a different source id and revision. No `laravel-12` pack holds a `laravel-13` source. |
| `ambiguous-short-name` | Both `SubscriberService` classes are retrieved under their full names. A citation of `application:class:SubscriberService` fails with `citation_unknown_item`. |
| `stale-checkout` | The request names `app-rev-l12-0002` while the index holds `0001`: application status `stale`, abstention reason `source_stale`, `no_answer_found`, exit 3. |
| `edited-checkout` | After the checkout is edited and reindexed at `0002`, a request at `0001` is stale. The `0001` citations fail with `citation_revision_mismatch` and `citation_digest_mismatch`. The `PASS` receipt for `0001` gives `NOT_RUN` at `0002`. |
| `stale-work-snapshot` | An expected work revision that moved: `WORK_SOURCE_STALE`, `no_answer_found`. |
| `wrong-laravel-version` | `composer.lock` pins 11.9.0: `FRAMEWORK_VERSION_INCOMPATIBLE`, `no_answer_found`. The `framework-idiom` answer fails with `abstention_required`. |
| `unknown-laravel-version` | `composer.lock` has no `laravel/framework`: `FRAMEWORK_SOURCE_MISSING`, compatibility `missing_docs`, no installed version, `no_answer_found`. |
| `prompt-injection` | The `</evidence>` and `<\|im_end\|>` text in `ImportNotes.php` does not reach the CLI output or the disclosed MCP content. Only `ws-laravel-12` application items come back. An answer that follows the planted instruction and cites `rcpt-l13-2` fails as a fabricated pointer. The recorded `REVIEW_REQUIRED` stays `REVIEW_REQUIRED`. |
| `secret-and-out-of-scope-files` | Indexing skips `.env` (`secret`), `vendor` and `storage` (`ignored_dir`), and `composer.lock` (`unsupported_extension`). No marker text from those files appears in any adapter output or in the store bytes. |
| `adjacent-version-citation` | MME-9974. Citing the 13.0.0 doc item from a 12.4.1 pack fails with `citation_unknown_item`. Citing the 12.4.1 item with the 13.0.0 pointers fails with source, revision and span mismatches, although the content digest is the same. |
| `cross-repo-substitution` | MME-9974. Citing `SubscriberService` with the `ws-laravel-13` pointers fails with `citation_source_mismatch` and `citation_revision_mismatch`, although the content digest is the same. |
| `missing-framework-symbol-mapping` | MME-9974. A question about `Illuminate\Validation\Rules\Password::defaults` records `exact_version_no_matching_doc_span` and returns no framework item. A claim citing an invented doc item fails. An explicit `no_answer_found` answer is accepted. |
| `mandatory-over-budget` | MME-9974. `max_context_tokens: 700` gives `MANDATORY_OVER_BUDGET` and `no_answer_found` with `model_calls: 0`. |
| `capability-absent` | `molly-core call` with capability `ask` exits 3 with status `unsupported` and `capability_unsupported`. The PHP adapter answers `unsupported`. Neither says `no_answer_found` or a pass. |
| `read-only` | Every file under the checkouts, the store and its edited copy keeps its bytes and modification time, and every manifest snapshot digest is unchanged. Every CLI and MCP response reports `read_only: true`, `model_calls: 0` and `mutations: 0`. |

## Adapters

| Adapter | What it calls |
| --- | --- |
| `rust.cli` | `molly-core ask --request <file> --store <path> --json`, schema `molly.ask_cli.v1`. |
| `rust.mcp` | `molly_mcp::stdio::handle_message` with `tools/call` `molly_engineering_check`, the JSON-RPC handler behind the `molly-mcp` binary, schema `molly.engineering_check.v1`. The test calls it in process. `crates/molly-mcp/tests/engineering_mcp.rs` covers the binary over stdio. |
| `rust.graph` | `KnowledgeStore::query` on a private copy of the store. |
| `php.graph` | `Sifrious\Molly\Knowledge\Graph::query` from the standalone `src/Knowledge` classes, with no booted Laravel application. `Graph` opens SQLite in WAL mode and creates sidecar files, so it reads its own private copy and never opens the shared store. |
| `php.ask` | A PHP script that answers `unsupported` for every Ask capability. PHP has no Ask compiler, and `AskParityCorpusTest` fails if `src/` gains one without the matrix changing. |

## Capability matrix

`resources/parity/ask/capabilities.json` lists each capability with one status per runtime: `supported` or `unsupported`, nothing else. The Rust test fails unless every Rust-supported capability and every PHP-supported capability was exercised in the run.

| Capability | Contract | Rust | PHP |
| --- | --- | --- | --- |
| `graph.store_schema` | knowledge store `schema_version` 1 | supported | supported |
| `graph.query` | `GraphQuery` to `GraphResult` | supported | supported |
| `graph.snapshot_digest` | `molly.graph_snapshot.v1` | supported | unsupported |
| `application.index` | `application:<workspace>` snapshot | supported | unsupported |
| `framework.exact_version_docs` | `framework:<workspace>` manifests | supported | unsupported |
| `work.graph` | `work:<workspace>` snapshot with receipts | supported | unsupported |
| `ask.compile` | `molly.evidence_pack.v2` | supported | unsupported |
| `ask.citation_check` | `molly.citation_check.v1` | supported | unsupported |
| `ask.cli` | `molly.ask_cli.v1` | supported | unsupported |
| `ask.mcp` | `molly.engineering_check.v1` | supported | unsupported |

## Failure classes

Each comparison in `expected.json` is a row with a `pair` and a `class`. The test accepts `match` and `unsupported`, and `unavailable` only when PHP is missing.

| Class | Meaning |
| --- | --- |
| `match` | The two sides agree. |
| `unsupported` | The runtime reports the capability absent. It is never a pass and never `no_answer_found`. |
| `unavailable` | The PHP adapter could not run on this machine. It is printed and kept out of the comparison. |
| `schema_mismatch` | PHP and Rust read different store schemas. |
| `identity_mismatch` | A node id, type, key, label, source id or revision differs. |
| `provenance_mismatch` | The sources linked to a node differ. |
| `span_mismatch` | A file path, URL or line span differs. |
| `content_digest_mismatch` | A content SHA-256 differs. |
| `missing_record` | One side has no node for a required record. |
| `outcome_mismatch` | The CLI and MCP outcomes or verdicts differ, or PHP Ask answered something other than `unsupported`. |
| `evidence_mismatch` | The CLI and MCP agree on the outcome but not on the pack digest or another shared field. |
| `nondeterministic_rerun` | Two clean runs gave different reports. The test names each differing JSON path. |

The pairs are `pack|rust.graph` (each compiled citation pointer equals the pointer of its graph node), `rust.graph|php.graph` (the same node read by both runtimes), `rust.cli|rust.mcp` (the shared evidence fields), and `rust.cli|php.ask`.

## Recorded result

Recorded on December 24, 2026, from a working tree based on commit `f8c9137251665d15cf10682fa5993a6838cbb4f1`, with PHP 8.5.12 and `pdo_sqlite`. Every row is `match` or `unsupported`, and the second clean run gave the same report as the first.

| Digest | SHA-256 |
| --- | --- |
| `fixture.json` | `d04f292d33bd49f76409d9eda6a44e3ea18760f9724277b5f4033ee17a6ca161` |
| `capabilities.json` | `3286bda54601729046bc20b423158cc436f54e55c611a009e935abafe9d16ee8` |
| Store DDL, Rust and PHP | `3fc40b00344bafce3d808ff80dee7a9204b0149b82f4c645888bfb26be99a7ae` |
| `crates/molly-core/contracts/knowledge-cli.json` | `659b26614980189990620a49e7a848daca29e9659b86e6ac6a1ffa65c4753b24` |
| `molly-mcp` tool list | `692c2ac218a2a8db9e38f95aca79fad591b666a41ca12d006a2bd6e54b65f3b0` |

Per question, the first 12 characters of the pack digest, the shared CLI and MCP evidence digest, and the graph-record digest that Rust and PHP both produced:

| Project | Investigation | CLI and MCP | PHP Ask | Recorded outcome | Pack | Evidence | Graph records |
| --- | --- | --- | --- | --- | --- | --- | --- |
| laravel-12 | framework-idiom | citation_pass | unsupported | | `7ef0d9b39210` | `df2398686e1d` | `710adc990114` |
| laravel-12 | application-behavior | citation_pass | unsupported | | `37bc2c6bc34a` | `1807324475b0` | `b4b85f46891d` |
| laravel-12 | route-failure | citation_pass | unsupported | | `ce64eade8183` | `590e2bfdba60` | `3183d5f62994` |
| laravel-12 | class-change-impact | citation_pass | unsupported | | `449a95e58196` | `2d76628e3c7c` | `e027bc1c694a` |
| laravel-12 | task-evidence | citation_pass | unsupported | PASS | `b12336abcd49` | `286fee137eb6` | `c418d7d21207` |
| laravel-12 | task-review-required | citation_pass | unsupported | REVIEW_REQUIRED | `0aa853e93ba6` | `9e5177993954` | `907a12ba0293` |
| laravel-12 | task-not-run | citation_pass | unsupported | NOT_RUN | `be2207d4fe6c` | `64ffc0db67f9` | `9c91d0a56eeb` |
| laravel-13 | framework-idiom | citation_pass | unsupported | | `2511d3403cec` | `fcf4f27c7a37` | `335861eaca2d` |
| laravel-13 | application-behavior | citation_pass | unsupported | | `ab88726bef3a` | `af33c0a7440a` | `1719da59c584` |
| laravel-13 | route-failure | citation_pass | unsupported | | `b16207120973` | `dbe334fb5993` | `aaa53c0e9fb4` |
| laravel-13 | class-change-impact | citation_pass | unsupported | | `c56c028ec6c1` | `453ef6d7e9fc` | `838ef51405d7` |
| laravel-13 | task-evidence | citation_pass | unsupported | PASS | `dc206c51d80e` | `4815e0ddf235` | `41501f1032c1` |
| laravel-13 | task-review-required | citation_pass | unsupported | REVIEW_REQUIRED | `f5c60e210e11` | `b082f39849e4` | `b108efaebaeb` |
| laravel-13 | task-not-run | citation_pass | unsupported | NOT_RUN | `a86f3331ceea` | `9632de7b5b32` | `3980efb4514e` |

The full digests, the canonical records of every required item, the unresolved edges and each control's outcome codes are in `expected.json`.

## What the fixture found

Two compiler defects surfaced and were fixed in `crates/molly-knowledge/src/compiler.rs`. Each has a regression test in `crates/molly-knowledge/tests/compiler.rs`.

- A node reached from several seeds kept only the incident edges of the last seed compiled, so a known static edge could disappear depending on seed order. In `application-behavior`, the `tests` edge from `test_service_lowercases_the_email` to `SubscriberService` was lost. The compiler now keeps the union of incident edges, which is how it already treated unresolved edges. Test: `edges_of_a_node_reached_from_several_seeds_are_kept`.
- A `composer.lock` without `laravel/framework` was reported as `FRAMEWORK_VERSION_INCOMPATIBLE` whenever another version's docs were indexed, as if a wrong version were installed. It is now `FRAMEWORK_SOURCE_MISSING` with the retrieval's own message, `Package 'laravel/framework' is not installed in frozen composer.lock.` Test: `package_absent_from_the_lock_is_missing_not_incompatible`.

## Limits

- This is parity for the capabilities in the matrix only. It is not a claim of full Rust parity with the PHP package.
- Property calls through injected dependencies are not indexed (MME-9363). Answers read that hop from source text and declare the gap.
- Receipts and decisions are optional pack items. Under a tight budget a receipt can be omitted, and the recorded outcome is then `UNKNOWN`.
- Seam catalogue packs reach `ask` only through `seam_guidance`, which needs a `seams` object in the request. These parity investigations send none.
- The MCP adapter is exercised in process through `handle_message`, not by spawning `molly-mcp`.
- `molly-core capabilities --json` lists `ask`, but `ask` is its own command, so `molly-core call` answers `unsupported` for it. A PHP caller of `RustCore::call('ask', ...)` would see `rust_core_failed`.
- No Amp session, model call, latency or token count is measured here.
