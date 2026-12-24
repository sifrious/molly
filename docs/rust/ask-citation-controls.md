# Ask citation controls

> For maintainers. MME-9974. Negative controls for the MME-9856 compiler changes in [Molly #239](https://github.com/sifrious/molly/pull/239), run through `molly-core ask` and the read-only engineering MCP check tool. They do not count toward the three successful workflows.

[`crates/molly-core/tests/ask_citation_controls.rs`](../../crates/molly-core/tests/ask_citation_controls.rs) builds private knowledge stores from checked-in inputs and asks most questions twice. The first time runs the `molly-core ask` binary. The second time sends the same request to `molly_engineering_check` through `molly_mcp::stdio::handle_message`, the handler the `molly-mcp` binary calls for each stdin line. When a step runs on both boundaries, the test checks that they return the same outcome, `pack_sha256`, blockers, omissions and citation violations. Steps that only collect records for a later step, such as asking the control store for its `helpers` record, run through `molly-core ask` alone.

The compiler unit tests in [`crates/molly-knowledge/tests/compiler.rs`](../../crates/molly-knowledge/tests/compiler.rs) cover the same compiler directly. These controls check what a caller of Ask receives.

## Run the controls

```bash
cargo test --offline -p molly-core --test ask_citation_controls
```

Everything runs offline from local fixtures. No account, model, network service or person is needed.

To write one sanitized evidence record per case, name a directory:

```bash
MOLLY_ASK_CONTROLS_EVIDENCE_DIR=$PWD/docs/rust/evidence/ask-citation-controls/run-3 \
  cargo test --offline -p molly-core --test ask_citation_controls
```

Each record lists the exact command of every step, the git `HEAD` and whether the worktree had changes, the SHA-256 of the test source, every fixture digest, the expected and observed result, and the exit status. Temporary paths appear as `$CASE_DIR`. Without the variable, the test writes nothing.

## Fixtures

The inputs live in [`crates/molly-core/tests/fixtures/ask_citation_controls/`](../../crates/molly-core/tests/fixtures/ask_citation_controls/stores.json). `stores.json` says which snapshots each store loads into which workspace. Every test first compares the files on disk with `digests.sha256` and fails on any changed, added or missing file. After an intended change, regenerate the list from that directory:

```bash
find . -type f ! -name digests.sha256 ! -name .DS_Store | sed 's|^\./||' | LC_ALL=C sort \
  | xargs shasum -a 256 > digests.sha256
```

| Fixture | Role |
| --- | --- |
| `framework/laravel-13.31.0-symbols.json` | Control. Eight Laravel 13.31.0 pages. `Illuminate\Support\Str` maps to the `helpers` page. |
| `framework/laravel-13.31.0-topics.json` | Case 1 fault. The same eight pages indexed by topic slug only. The `helpers` text still names `Illuminate\Support\Str::substr`. |
| `framework/laravel-13.30.0-symbols.json` | Case 2 fault. The adjacent 13.30.0 release with the same mapping and byte-identical page text. |
| `application/commit-app-rev-2.json` | Control. `CommitSummarizer` at the pinned revision `commit-app-rev-2`. |
| `application/commit-app-rev-1.json` | Case 3 fault. The earlier revision, before `deterministicSummary` was added. |
| `application/sibling-app.json` | Case 2 fault. Another repository with a byte-identical `app/Services/CommitSummarizer.php` at `sibling-app-rev-7`. |
| `application/ledger-app.json` | Case 3 fault. `AuditTrail.php` and `LedgerExporter.php`, which share no source line. |
| `requests/framework-question-13.31.0.json` | Asks how `CommitSummarizer::prompt` uses `Illuminate\Support\Str::substr`. Only that method is mandatory. |
| `requests/framework-question-13.30.0.json` | The same question from a client pinned to 13.30.0. |
| `requests/sibling-framework-question-13.31.0.json` | The same question in the sibling repository's own scope. |
| `requests/nested-spans-rev-2.json`, `requests/nested-spans-rev-1.json` | The whole service file and its protected test are mandatory, pinned to each revision. |
| `requests/ledger-overflow.json` | Both ledger files are mandatory. |

No request sets `policy`, so every case runs at the 4,096-token default. Each request that pins Laravel carries the `composer_lock` summary of its lock fixture, and the test checks that. The lock references are placeholders, and the page text is written for these fixtures, not copied from the Laravel documentation.

## The control

`control_answers_with_exact_citations_at_the_default_budget` asks the framework question against the control store. Ask returns `grounded_allowed` with exit 0. The pack holds `framework:laravel/framework@13.31.0:helpers` at docs revision `laravel-docs-13.31.0-r1` and has no `exact_version_no_matching_doc_span` omission. A second run returns the same bytes. An answer that cites the `helpers` page as `framework_doc` and the `prompt` method with every source record returns `citation_pass` with exit 0.

The nested-span request returns `grounded_allowed`. An answer that cites all eleven mandatory records in full returns `citation_pass`.

## Case 1: topic slug only

`case_1_topic_slug_snapshot_reports_no_matching_doc_span` asks the same question after the symbol mapping is removed.

| Step | Expected and observed | Exit |
| --- | --- | --- |
| Topic-slug-only snapshot, no candidate | `grounded_allowed`, no framework items, omission `exact_version_no_matching_doc_span` for `laravel/framework@13.31.0`, framework source `available` and `supported`, trace line `framework:diagnostic=exact_version_no_matching_doc_span:pkg=laravel/framework:version=13.31.0` | 0 |
| Citation of the `helpers` page taken from the control pack | `citation_fail`, `citation_unknown_item`, one fabricated pointer | 3 |
| The `prompt` method cited with `kind: "framework_doc"` | `citation_fail`, `citation_kind_mismatch` | 3 |
| The `prompt` method cited as application evidence | `citation_pass` | 0 |

Three application items name `Illuminate\Support\Str`: the service file and two `framework_seam` items. All three stay in the `application` namespace. No framework item is made from them, and no cross-namespace edge reaches the framework graph.

## Case 2: adjacent release and sibling repository

`case_2_adjacent_version_and_sibling_repository_citations_are_rejected` loads the same symbol from Laravel 13.30.0 and takes citations from another repository. The 13.30.0 page has the same text and `content_sha256` as the 13.31.0 page. The sibling's `helpers` record differs only in `source_id`. Its `prompt` method record differs in `source_id` and `revision`. Item id, span, content and digest match.

| Step | Expected and observed | Exit |
| --- | --- | --- |
| A 13.30.0 lock against the 13.30.0 store, as a check of the fault input | `grounded_allowed` with `framework:laravel/framework@13.30.0:helpers` | 0 |
| A 13.31.0 lock with only 13.30.0 indexed | `no_answer_found`, blocker `FRAMEWORK_VERSION_INCOMPATIBLE`, omission `incompatible_framework_version_withheld` | 3 |
| A 13.31.0 lock with 13.31.0 topics beside 13.30.0 symbols | `grounded_allowed`, no framework items, `exact_version_no_matching_doc_span`. The 13.30.0 page is never substituted. | 0 |
| Citation of the 13.30.0 page | `citation_fail`, `citation_unknown_item` | 3 |
| Sibling `helpers` and `prompt` records cited against this repository | `citation_fail`. The `helpers` claim fails with `citation_source_mismatch`. The `prompt` claim fails with `citation_source_mismatch` and `citation_revision_mismatch`. | 3 |
| The same claims with this repository's records | `citation_pass` | 0 |

## Case 3: nested spans, revisions and overflow

`case_3_nested_spans_keep_revision_bound_citations_under_compaction` asks the nested-span request at `commit-app-rev-2`. Eleven mandatory records include seven nested spans: the class, four methods, the test class and the test method. Uncompacted, the mandatory records estimate 4,632 tokens. With the 128 reserved tokens that exceeds 4,096. The pack estimates 3,974 of 4,096 with estimator `molly.bytes_div4_framed.v2` and no blockers. `render_evidence_pack_for_prompt` compacts six nested spans. `deterministicSummary` is shorter than its compact reference, so it is shown whole. Every canonical record keeps its full content, a `sha256` that matches that content, and revision `commit-app-rev-2`. The MCP item view returns the same record for each nested span.

| Step | Expected and observed | Exit |
| --- | --- | --- |
| Records from `commit-app-rev-1` cited against `commit-app-rev-1` | `citation_pass` | 0 |
| The same records cited against `commit-app-rev-2` | `citation_fail`. Five nested spans with unchanged text, span and source fail with `citation_revision_mismatch` alone. | 3 |
| `nested-spans-rev-1.json` against the index at `commit-app-rev-2` | `no_answer_found`, application source `stale`, no application items, abstention reason `source_stale` | 3 |

`case_3_disjoint_mandatory_overflow_refuses_before_any_model_call` makes both ledger files mandatory. Ask returns `no_answer_found` with blocker `MANDATORY_OVER_BUDGET` and exit 3. The `LedgerExporter.php` file and class are omitted as `mandatory_over_budget` at 2,528 and 2,518 estimated tokens. Asked alone, `AuditTrail.php` estimates 2,802 tokens and `LedgerExporter.php` 2,942, and each returns `grounded_allowed`.

No step calls a model. `molly-core ask` has no model path, and every response reports `model_calls: 0`. Each case also points `MOLLY_OPENAI_BASE_URL` and `MOLLY_LIVE_OLLAMA_URL` at a listener on a free loopback port. The listener accepted no connection in any case.

## The `framework_doc` fix

Before this change, the case 1 step that cites the `prompt` method with `kind: "framework_doc"` returned `citation_pass` with exit 0. The claim said Laravel 13.31.0 documents `Str::substr`, and the only evidence was application text, so Ask accepted framework support from application text alone. The citation checker treated `kind` as an unchecked hint.

`verify_single_citation` in [`crates/molly-knowledge/src/citation_check.rs`](../../crates/molly-knowledge/src/citation_check.rs) now adds `ViolationCode::CitationKindMismatch` (`citation_kind_mismatch`) when a `framework_doc` citation resolves to an item outside the framework namespace. The citation becomes `unverified` and the claim fails. Other kinds, such as `path_line` and `work_item`, are still not checked. `framework_doc_kind_must_resolve_to_a_framework_item` in `crates/molly-knowledge/tests/citation_check.rs` covers the rule. [`pre-fix-case-1.log`](evidence/ask-citation-controls/pre-fix-case-1.log) is the case 1 run with the fix reversed.

## Finding: the matched page ranks last

When a qualified symbol matches the control snapshot, framework retrieval walks the graph to depth 2. From the symbol node it reaches the package node, and from there every page of the package. All eight pages enter the pack with the same selection reason, `matched seed 'Illuminate\Support\Str'`, though only `helpers` documents the symbol. Optional framework pages are then ordered by span width, so the 14-line `helpers` page sorts last.

The nested-span step of the control shows the effect. At the 4,096-token default, the pack keeps six unrelated pages, `eloquent` first, and omits `helpers` as `over_budget`. The framework question in the control has a single mandatory method, so every page fits there and `helpers` is present. These controls record this behavior and do not assert it. Changing it touches framework retrieval in `crates/molly-knowledge/src/framework_docs.rs` or ranking in `crates/molly-knowledge/src/compiler.rs`, and needs its own ticket.

## Evidence

[`evidence/ask-citation-controls/runs.json`](evidence/ask-citation-controls/runs.json) records two runs. Each started from a new empty `CARGO_TARGET_DIR` that compiled 124 crates, and each wrote its records to its own directory.

| Run | Command | Tests | Exit |
| --- | --- | --- | --- |
| 1 | `CARGO_TARGET_DIR=<new> MOLLY_ASK_CONTROLS_EVIDENCE_DIR=$REPO/docs/rust/evidence/ask-citation-controls/run-1 cargo test --offline -p molly-core --test ask_citation_controls` | 6 passed, 0 failed | 0 |
| 2 | The same with `run-2` | 6 passed, 0 failed | 0 |

Both runs were taken at `HEAD` `65ccb28f9687f45e52d43d3ee4fda414fc7b765d` (this change rebased onto `origin/main` at `3a06b08c`, which includes MME-9855) with a clean worktree, test source SHA-256 `c25df375570fc01ed958e592b4e76fb6a0d92907cc55150f1fbf2ca4bf4e69fd`, and `digests.sha256` SHA-256 `e4fceaef21158f7c1e7b3a3681b9936c07839309bdeda5e34d9ed059a76b0afa`. The five case records are byte-identical between the runs. `runs.json` lists their digests, and `cargo-test.log` in each run directory has the cargo output with local paths replaced.

`runs.json` also records a compatibility run against `origin/main` at `1b9f7555`, which includes MME-9852 ([Molly #258](https://github.com/sifrious/molly/pull/258)). With this change copied on top, `ask_citation_controls`, `ask_cli` and `ask_seams` passed (6, 6 and 10 tests), and so did the `citation_check`, `engineering_mcp` and `engineering_seams` suites. That run wrote no evidence records.

## Limitations

- The MCP side calls `molly_mcp::stdio::handle_message` in the test process. `cargo test -p molly-core` does not build the `molly-mcp` binary, so the stdio read loop and the binary's flag parsing are not exercised here. `crates/molly-mcp/tests/engineering_mcp.rs` drives the binary.
- The runner path is not exercised. `molly-run` compacts against projected `<file>` blocks, and that path is still covered only by the compiler and prompt unit tests.
- The loopback listener shows that no model endpoint was contacted. It cannot show that no model code exists in a path, and `molly-core ask` has none.
- In Ask mode, a stale application index adds no blocker code. Ask abstains through the source status instead.
- The evidence records were refreshed in a later commit, so they name `65ccb28f`, the commit checked out when the two runs were taken, rather than the commit that stores them.
