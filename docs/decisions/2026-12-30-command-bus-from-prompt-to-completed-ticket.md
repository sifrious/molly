# A command bus from the initial prompt to the completed ticket

Date: 2026-12-30
Status: accepted

Mary asked for this on December 30, 2026: "We need to formalize in architecture that a command bus happens from the initial prompt to the completed ticket", and "Also maintain decoupling with the steps."

## Why

An audit the same day found that the private local orchestrator called `molly-core run` with a hand-written five-stage workflow and never passed `--loop`. Molly's twelve loop steps and the Tarpit review were skipped, and no record showed that they had been skipped. [The loop records and the facilitator](../rust/loop.md) already say that, without `--loop`, `molly-core run` does not ask the facilitator, and that the caller runs the other steps. This decision closes that gap.

## Decision

1. **One bus, from intake to completion.** Each ticket moves only by commands dispatched through one command bus. It starts with the intake command, which carries the initial prompt or ticket, and ends with the completion command, which marks the ticket Done in Linear with the PR or SHA. Every step of the configured workflow, including Tarpit and verification, is a command with exactly one handler. Step agents and group agents are handlers too.
2. **The ledger records every dispatch.** The bus appends each dispatch and its result to the ticket's ledger. The ledger shows which steps ran, in which order, with which workflow revision, agent and model. It builds on the hash-chained [run journal](../rust/command-journal.md) and the loop journal in [loop.md](../rust/loop.md).
3. **Steps stay decoupled.**
   - A step handler receives only its own command and returns only its result or events.
   - No step calls, imports or knows about another step.
   - Routing to the next command belongs only to the bus and the workflow config it executes.
   - Handlers are swappable through the container or config, following the Seam rule. In PHP this is the Laravel container and `StepHandler` registration ([seams](../seams.md), [customize a step](../customize-steps.md)). In Rust it is the step records and checks in `crates/molly-loop`, which already keep each step's record separate.
4. **Runners and clients only submit and read.** The local orchestrator, the Claude lanes, Burdgen and the CLI may only submit the intake command and read the ledger. They never run steps directly and never hand-write or supply a workflow.
5. **The bus enforces the configured workflow.** The bus runs the user's configured workflow, whatever its number of steps and conditional order. No configured step on the taken path can be skipped. Completion is refused unless the ledger shows every step on the taken path dispatched. The twelve loop steps (`hypothesis`, `evidence`, `statement`, `inventory`, `fix`, `system_check`, `plan_comparison`, `drafts`, `publish`, `monitor`, `compare`, `follow_up`; see [the Factory read contract](../factory-contract.md)) plus Tarpit and verification are the shipped default workflow, not a hard minimum.

## Workflow config

- **One shared config.** Burdgen's Loop route editor (MME-2271) and Molly's local UI edit one shared workflow config, and the bus executes it. It builds on the declarative workflow engine in MME-9524 and the workflow schema in `contracts/wave0/schemas/workflow.schema.json`. A run pins the workflow revision it started with, as MME-4975 and MME-9524 require.
- **Scope.** A workflow attaches per project or repo.
- **Levels.**
  - *Default:* a read-only, built-in workflow, the twelve loop steps plus Tarpit and verification, that ships with Molly. The user can always reset to it.
  - *Global:* the user's own workflow, applied to every project without one. It is created as a copy of the default.
  - *Project:* a per-project workflow that overrides global.
  - Resolution order is project, then global, then default. The UI shows which level is in effect.
- **Copy and reuse.** Any workflow can be copied to another project, or saved as a named template and applied elsewhere. A copy is independent of its source.
- **Same validation at every level.** Typed I/O must match, only built-in step types are used, and every loop-back has a max-attempts limit.
- **Typed I/O.** Each step declares input and output schemas. The bus and the editor reject mismatched wiring.
- **Conditionals** can branch on a step's `pass`, `fail` or `not_run` result; values in a step's output; ticket labels, type or size; Tarpit findings and severity; and retry count or elapsed time.
- **Step types.** Only built-in step types exist. Users arrange and configure them, and cannot define new ones.
- **Loop-backs** are allowed, and each loop-back edge must carry a max-attempts limit.

## Agents

- **Step agents.** Every user-configured step automatically gets its own agent. Its model, prompt and tool allowlist are editable in that step's form. It acts only on its step's typed input and output.
- **Group agents.** Steps can be grouped in the graph, and each group automatically gets a group agent, which the bus dispatches as a handler. The group agent sees the whole group. Before each step in the group is dispatched, it attaches the context and guidance that step needs to that step's command, as a typed `group_context` field, because step agents are blind to other steps. After the group's steps, it reviews the group's combined output and can return a retry request, within the max-attempts limit, or a result. It never calls step agents directly.
- **Models.** In the UI the user can set any step or group agent to any available model, per node: local Ollama models, Claude, Gemini, or other configured providers. Model choice is part of the node's config and goes through the same container or config seam, so swapping models needs no code change.
- **Decoupling.** Agents never call or message each other directly. All routing goes through the bus, and the ledger records every agent dispatch.

## Step 3 retrieval and the decisions graph

- **Step 3 (`statement`) retrieval.** It uses mostly deterministic retrieval through Molly's shared retrieval contract, the three-graph RAG, which can be extended to more graphs. It gets version-appropriate docs, pinned to the project's lockfile versions; design patterns; and architecture decisions. It uses all registered graphs to find reusable structures, following the existing rule that step 3 uses all RAG graphs. Every plan claim cites the retrieved item ids. Free-form model search is a fallback only, and when it is used, the ledger records that. The evidence pack described in [the knowledge graph](../knowledge-graph.md) already reads the framework docs pinned to `composer.lock`, the application graph, the work graph and every registered graph, and lists recorded decisions among the reusable candidates.
- **Decisions feed the graph.** Decisions and insights from `follow_up`, and accepted ADRs, are written into a decisions graph namespace, registered like any other graph. Later step 3 retrieval reads it. The write is a command on the bus and is recorded in the ledger.

## UI: views and reusable panels

The canvas, inspector and forms are shared by Burdgen's Loop route editor and Molly's local UI.

| View | What it does | Panels |
| --- | --- | --- |
| Workflow library | Lists default, global, project and template levels | Workflow list, config-level badge, copy/apply dialog |
| Graph editor | Langflow-style editing: steps are nodes, conditionals are drawn branches or edges, loop-back edges carry a max-attempts limit | Graph canvas, step palette, inspector, toolbar, validation panel, config-level badge |
| Step editor (in the inspector) | Edits one step | Step details form, input/output schema editor, tool allowlist, agent and model picker |
| Group editor | Edits one group and its group agent | Group-context rules, agent and model picker, retry policy |
| Edge/conditional editor | Edits one edge | Condition builder, retry policy |
| Run ledger | Shows the dispatches and the taken path of one ticket | Run timeline, step result viewer, graph canvas (read-only) |
| Project workflow settings | Chooses the workflow for one project or repo | Config-level badge, copy/apply dialog |

| Panel | Inputs it needs |
| --- | --- |
| Graph canvas | The workflow config; nodes, groups, conditional and loop-back edges; edit or read-only mode; for a run, the taken path |
| Step palette | The built-in step types |
| Inspector | The selected node, group or edge |
| Step details form | Type, name, description, notes |
| Agent and model picker | Available providers and models; provider, model, prompt, output cap, timeout |
| Input/output schema editor | Typed fields with name, type, required, description, example |
| Tool allowlist | The tools the step may call |
| Group-context rules | The group's steps and the `group_context` schema |
| Condition builder | Result, output field, ticket labels/type/size, Tarpit severity, retries or elapsed time; and/or |
| Retry policy | Loop-back target, required max attempts, backoff |
| Validation panel | The workflow config and available models. Blocks save on type mismatch, missing max-attempts, unreachable steps, or an unavailable model |
| Config-level badge | Which level is in effect: project, global or default |
| Copy/apply dialog | Copy, save as template, apply template, reset to default |
| Workflow list | Default, global, project workflows and templates |
| Run timeline | The ticket's ledger entries |
| Step result viewer | One step's typed output, result and findings |
| Toolbar | Save, validate, undo/redo, versions, test-run |

## What this changes

- `molly-core run` without the loop can no longer carry a ticket to Done. A caller-supplied workflow is refused; the workflow comes from the resolved config.
- A ticket whose ledger lacks a step on its taken path cannot be marked Done.
- The existing facilitator stays the part that decides which loop step is next. It becomes the sequencing layer behind the bus for the default workflow.

## Tickets

Parent: MME-10161.

| Ticket | Work |
| --- | --- |
| MME-10162 | Command bus that records every dispatch and result in the ticket ledger |
| MME-10163 | Step handlers behind the bus, decoupled from each other |
| MME-10164 | Shared workflow config the bus executes |
| MME-10165 | Workflow levels: default, global, project, copy and templates |
| MME-10166 | Runners and clients may only submit intake and read the ledger |
| MME-10167 | Completion guard |
| MME-10168 | Step agents and group agents, with typed `group_context` |
| MME-10177 | Step 3 (`statement`) retrieval through the shared retrieval contract |
| MME-10178 | Decisions and insights feed a decisions graph |
| MME-10169 | View: workflow library |
| MME-10170 | View: graph editor |
| MME-10171 | View: step editor |
| MME-10172 | View: group editor |
| MME-10173 | View: edge and conditional editor |
| MME-10174 | View: run ledger |
| MME-10175 | View: project workflow settings |
| MME-10176 | Shared panels: validation, agent and model picker, schema editor |

This record is project memory. It does not start an agent, change verifier policy, or open a pull request.
