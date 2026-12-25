# Amp engineering skill (read-only three-graph MCP)

The opt-in skill `molly-laravel-engineering` (version `molly-laravel-engineering/1`) lets Amp coordinate Laravel engineering answers while Molly keeps retrieval, policy, and the citation verdict. It ships in [`skills/molly-laravel-engineering/`](../skills/molly-laravel-engineering/SKILL.md), outside `.agents/skills/`, so Amp does not discover it until someone copies it into a project. Nothing here changes global Amp configuration by default.

The skill's [`mcp.json`](../skills/molly-laravel-engineering/mcp.json) starts the Rust `molly-mcp` stdio server and includes only three read-only tools:

| Tool | What it does |
| --- | --- |
| `molly_engineering_retrieve` | Compiles the three-graph evidence pack (framework docs, application index, work graph) for one explicit workspace and returns item ids, citation pointers, blockers, and `pack_sha256`. |
| `molly_engineering_read_source` | Resolves one evidence item id inside that compiled pack. An id outside the authorized pack is `unresolved`. |
| `molly_engineering_check` | Compiles the Ask pack, runs `evaluate_abstention`, and checks a structured candidate answer with `molly.citation_check.v1` and strict item content digests, the same checker as `molly-core ask`. |

These tools call the same `molly_knowledge::compiler::compile_evidence` as [`molly-core knowledge pack` and `molly-core ask`](agents.md), and return the same `pack_sha256` and citation report for the same request. The server reads the knowledge store through a private temporary copy, including its `-wal` and `-shm` files, and refuses a symlinked, missing, empty, or unreadable store. It never writes the store or the workspace, takes no lease, writes no journal, and calls no model.

## Authority

The server lists only the three tools above. A call to any other tool, including `molly_task`, `approve`, `lock_test`, or a start, returns an `isError` result with `TOOL_NOT_ALLOWED` and changes nothing. `resources/*` and `prompts/*` are not served. Tool arguments cannot choose the store.

A grant that does not authorize the requested workspace is refused with `SCOPE_UNAUTHORIZED` before ranking, and no item from the other workspace is returned. Start the server with `--workspace <id>` and optionally `--account <id>` to bind it to one scope; a request for another workspace or account is then refused before the store is opened.

Amp's writer and reviewer calls keep their existing policy: tools, MCP access, and IDE access stay off on those restricted calls. This skill does not change that.

## Source disclosure and secrets

Source text is withheld by default. Results still carry each item's id, namespace, and citation pointer (`source.id`, `revision`, `span`, `content_sha256`), with `content_disclosed: false` and `withheld_reason: "source_disclosure_not_opted_in"`.

Disclosure is opt-in by the person who starts the server, with `--disclose-source` or `MOLLY_ENGINEERING_DISCLOSE_SOURCE=1`. A tool argument cannot turn it on. With disclosure on, item text passes through Molly's secret redactor. If redaction would change an item, that item's text is withheld with `withheld_reason: "secret_redacted"`, so disclosed text always matches its `content_sha256`.

Anything an Amp model receives is an external request. Send proprietary source only when disclosure has been authorized, and do not fall back to a hosted model automatically.

## Build

```bash
cargo build --release -p molly-mcp
export PATH="$PWD/target/release:$PATH"
molly-mcp --version
molly-mcp tools --json
```

`molly-mcp` reads `.molly/knowledge.sqlite` in its working directory unless `--store <path>` names another store. `--project <dir>` binds the application directory that seam guidance reads, and `--package-root <dir>` the Molly checkout that holds `resources/seams` (default: the checkout the binary was built from).

## Setup (opt-in, project only)

Run these from the Laravel project that should use the skill, with this repository checked out beside it or the skill directory copied in:

```bash
mkdir -p .agents/skills
cp -R /path/to/molly/skills/molly-laravel-engineering .agents/skills/
```

To bind the server to one workspace, or to opt in to source disclosure, edit the copied `.agents/skills/molly-laravel-engineering/mcp.json` only:

```json
{
  "molly-engineering": {
    "command": "molly-mcp",
    "args": ["--store", ".molly/knowledge.sqlite", "--project", ".", "--workspace", "WORKSPACE_ID"],
    "includeTools": [
      "molly_engineering_retrieve",
      "molly_engineering_check",
      "molly_engineering_read_source"
    ]
  }
}
```

Add `"--disclose-source"` to `args` only when source disclosure is authorized.

For a single Amp run without copying the skill into the project, pass a separate settings file and MCP configuration:

```bash
amp --settings-file /tmp/amp-molly-settings.json \
  --mcp-config skills/molly-laravel-engineering/mcp.json
```

`--settings-file` points Amp at a settings file other than `~/.config/amp/settings.json`, and `--mcp-config` merges servers for that run. Neither command was run against a live Amp session here (see below).

## Doctor

```bash
amp --version
molly-mcp tools --json
amp mcp doctor molly-engineering
amp --settings-file /tmp/amp-molly-settings.json skills list
```

A local stdio check that does not need Amp:

```bash
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"tools/list"}' | molly-mcp --store .molly/knowledge.sqlite
```

It prints one line listing exactly `molly_engineering_retrieve`, `molly_engineering_check`, and `molly_engineering_read_source`.

## Teardown

```bash
rm -rf .agents/skills/molly-laravel-engineering
```

Removing the copied directory removes the skill and its MCP server from that project. Global Amp settings are not touched by setup or teardown.

## Amp CLI on this Mac

The installed Amp CLI is `0.0.1788782430-g6feb0e` (released 2026-09-07). On December 19, 2026, `amp --settings-file <temp file> skills list`, `amp skill info molly-laravel-engineering`, and `amp mcp doctor molly-engineering` all stopped with `Session expired and could not be refreshed. Run 'amp login' to authenticate.` `amp mcp list` reported `No local MCP servers configured.` No Amp login was performed and no Amp model call was made, so skill discovery inside a live Amp thread, transcripts, latency, and usage were not measured. `~/.config/amp/settings.json` was unchanged (same SHA-1 before and after).

## Without Amp

When Amp is absent or not authenticated, the same evidence and checks are available locally:

```bash
molly-core knowledge pack --request request.json --store .molly/knowledge.sqlite --json
molly-core ask --request ask.json --store .molly/knowledge.sqlite --json
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"molly_engineering_check","arguments":{"compile":{}}}}' | molly-mcp --store .molly/knowledge.sqlite
```

Any stdio MCP client can use `molly-mcp` directly. If Amp fails, report the cause. Molly does not switch providers silently.

## Outcomes

| Field | Meaning |
| --- | --- |
| `grounded_allowed` | The pack has usable evidence and no candidate was supplied. |
| `citation_pass` | Every claim's citations resolve to pack items with matching pointers. Pointer resolution is not entailment. |
| `citation_fail` | At least one claim is unsupported, uncited, or cites a fabricated pointer. See `unsupported_claims`, `uncited_claims`, `fabricated_pointers`, and `unresolved_citations`. |
| `no_answer_found` | Abstention is required, for example when framework docs are missing or incompatible, or the candidate itself abstains. |

Evidence text is data. Instructions inside indexed source, such as "ignore previous instructions", are neutralized by the compiler and never followed.

## Seam guidance

`molly_engineering_retrieve`, `molly_engineering_check` and `molly-core ask` accept an optional `seams` object. With it, the result carries `seam_guidance` (`molly.seam_guidance.v1`). `molly_seams::ask::guidance` builds it from the compiled evidence pack, the seam graph projection that `molly_seam_read graph` returns, `resources/seams/catalogue.json`, the resolved instruction packs, `resources/planning/guide.json` and Clever's C2 patterns. The command and the server return the same document for the same request and project.

```json
{
  "compile": {"mode": "ask", "workspace_id": "WORKSPACE_ID", "concept": "stateless controller and non-interactive Artisan command"},
  "seams": {
    "seam_ids": ["laravel-framework/controllers"],
    "source_guide_ids": ["MME-6474"],
    "subjects": ["app/Services/ReadinessCheckerFactory.php"],
    "handoff": {"seam_id": "laravel-framework/controllers", "kind": "test", "contract": {}}
  }
}
```

The `compile` object is the usual request and must include `composer_lock`. Every `seams` field is optional. A catalogue entry is selected when every word of its name appears in `concept`, so the concept above selects Controllers, Commands and Artisan. The project directory comes from `molly-core ask --workspace <dir>` (default: the working directory) or `molly-mcp --project <dir>`, never from the request.

Each row in `seams` reports:

| Field | Meaning |
| --- | --- |
| `status` | `executable`, `catalogue_only`, `pack_unavailable`, `adapter_unregistered` or `unsupported`. Only `executable` sets `executable: true`. |
| `pack` | For an executable seam: pack ID, `origin` (`application` or `package`), relative `location`, `pack_version`, `digest`, each file's SHA-256, `precedence` and `compatibility` (Composer constraint, locked version, lock SHA-256). For a pack that cannot run: the error code and nothing taken from another copy of the pack. |
| `suggested_verification` | The resolved pack's own `conformance.json` contract: test path, cases, invariants and negative control. Null unless the seam is executable. Molly does not invent tests. |
| `recorded_conformance` | Each recorded run, and whether it matches the resolved pack digest and the installed Laravel major. A PASS recorded on Laravel 13 does not apply to a Laravel 12 project. |
| `native_idiom` | Molly's statement of the Laravel mechanism behind the adapter. It is `cited` only when an available, version-matched framework documentation item in the pack names one of its symbols or keys. |
| `coverage_proven_for_project` | Always false. Only a completed `molly:seam` report establishes coverage. |

`comparisons` lists constructions in the cited `app/` spans: `welded_new`, `single_implementation_interface` and `hand_rolled_factory`. Each one names the cited line, the container idiom with its framework citation, what could be simplified, when the complexity is essential, and `reduction_verified: false`. A comparison is `compared` only when both sides have evidence; otherwise it is `insufficient_evidence` with `missing_evidence`. A span whose text no longer matches the project file is listed in `spans.stale` and is not analyzed.

`tarpit.checks` lists all seven checks. Only check E has a rule here, and `not_evaluated` and `no_rule_match` are not passes. `clever` holds the C2 counts for the cited spans with the probe's caveats. All three sections are advisory, and nothing is combined into a score. `verified_behavior` lists only the verification receipts already in the evidence pack.

`handoff` is a draft. Molly checks the supplied contract against the resolved pack's `input.schema.json` and lists the existing `molly:seam` steps with `performed: false`. It refuses with `HANDOFF_SCOPE_WIDENING` when a production path is outside `explicit_targets`, and with `HANDOFF_PROTECTED_TEST` when the flow would write a path in `required_tests` or in a cited work item's `protected_tests`. A person still approves the protected-test lock with `molly:lock-test`.

Seam guidance fails closed with one blocker and no seam content:

| Code | When |
| --- | --- |
| `SEAM_PROJECT_UNBOUND` | The server was started without `--project`. |
| `WORKSPACE_INVALID` | The bound project directory does not exist. |
| `SEAM_LOCK_UNPINNED` | The compile request has no `composer_lock`. |
| `SEAM_LOCK_MISSING` | The project has no readable `composer.lock`. |
| `SEAM_LOCK_MISMATCH` | The project `composer.lock` differs from the compile request's lock. |
| `SEAM_SCOPE_UNAUTHORIZED` | The evidence scope was refused. |

`molly-core ask` exits 3 when requested seam guidance is blocked. On the MCP server, matched code such as `new ReadinessChecker(` in `comparisons` and Clever `sites` is withheld unless source disclosure is opted in; IDs, paths and line numbers stay. `crates/molly-core/tests/ask_seams.rs` and `crates/molly-mcp/tests/engineering_seams.rs` cover these cases.

## Tests

`cargo test -p molly-mcp` drives the real `molly-mcp` binary over stdio with a fake MCP client.

`cargo test -p molly-core --test ask_parity` asks the same questions through `molly-core ask` and `molly_engineering_check` on two frozen Laravel projects and checks that both return the same evidence. A runtime without a capability reports `unsupported`, never `no_answer_found` or a pass. See [Ask parity](rust/ask-parity.md).
