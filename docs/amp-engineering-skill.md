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

`molly-mcp` reads `.molly/knowledge.sqlite` in its working directory unless `--store <path>` names another store.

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
    "args": ["--store", ".molly/knowledge.sqlite", "--workspace", "WORKSPACE_ID"],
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

## Tests

`cargo test -p molly-mcp` drives the real `molly-mcp` binary over stdio with a fake MCP client.
