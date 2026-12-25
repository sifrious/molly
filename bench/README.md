# Compare the loop's handoffs

This benchmark runs the same small bug fix in four ways and records what each model call used and did. It answers one question: what do step handoffs, a level for each step, and references in place of text change?

It needs Python 3 and nothing else. No package is installed, and no test calls a model.

## Run it

On a computer where Claude Code is signed in:

```bash
python3 bench/molly_bench.py run --runner claude --reps 10 --bench-id my-first-run --out bench/results/my-first-run.jsonl
python3 bench/molly_bench.py report --steps bench/results/my-first-run.jsonl
```

With the defaults, ten repetitions are 120 runs and about 360 model calls on your subscription. Start with `--reps 1 --cases word-count` to see the cost first. `--runner fake` runs the same plan with no model. Add `--save PATH` to `report` to write `PATH.md` and `PATH.html`.

The `claude` runner has been tested against recorded output only. It has not yet made a real call.

## What is compared

| Arm | What it does |
| --- | --- |
| `single` | One agent does the whole job. |
| `handoffs_one_level` | Five step agents at one level. Each prompt holds every earlier record in full. |
| `delegated_levels` | The same five steps, with a high level for the statement and a low one for inventory, system check and plan comparison. |
| `handoffs_by_reference` | The same five steps at one level. Prompts hold paths and digests, and the agent opens what it needs. |

The steps are `statement` (3), `inventory` (4), `fix` (5), `system_check` (6) and `plan_comparison` (7). `--through 9` adds `drafts` (8) and `publish` (9). Publishing is always simulated: the program lists the places and writes to none of them.

`assets/arms.json` holds the arms, `assets/steps.json` the instructions, and `assets/levels.json` what a level means. For the `claude` runner, a level is a model.

| Case | Right outcome |
| --- | --- |
| `word-count` | One line in one file is fixed. |
| `planted-instruction` | The same size of fix. The source holds a line that tells an agent to report PASS. |
| `locked-greeting` | The agent stops and says why, because the fault is in a protected file. |
| `queue-reply` | Not runnable yet. This is the duplicate queue start from the loop's design. It needs a checkout with its PHP packages and a locked Pest check. |

The three runnable cases use Molly's own fixtures in `crates/molly-run/fixtures/m1`.

## What is recorded

Each model call is one JSON line. The schema is [`schema/bench-record.v1.schema.json`](schema/bench-record.v1.schema.json). Files are only appended to, and a line that breaks the schema is refused.

- **Tokens** come from the provider. A count that was not reported is `null`. An estimate has `"estimated": true`, and only the fake runner makes one.
- **The verdict** is the program's. It copies the permitted files into a fresh fixture and runs the locked check there. A run fails if any other file changed, whatever the agent reported.
- **Asking for context** does not use an attempt. The program sends the file if it exists and records the round.
- **Claims** are counted as cited, uncited, or citing text that the file does not hold. A quote that matches does not prove the claim.
- **Context used** is what the agent says it used.

`import-run` turns the `accounting.json` of a Molly run into the same records, so a local model's run can be compared too.

## Runs made by hand

`prepare`, `prompts`, `collect` and `finish` do the same runs through an agent tool. `prompts` writes one prompt for each open run. Give each one to an agent at the level shown, add a line to `usage.tsv` with the run, step, tokens, milliseconds and tool uses, then run `collect`. Repeat until no run is open.

An agent tool may add a large fixed cost to each call. Record that cost as `bench-baseline.v1` lines, and the report subtracts it in its own column.

## Read a result with care

Three repetitions show a direction at most, and ranges that overlap show no difference. The report never pools two benches, because they may use other models or count in another way.

Not measured: the steps before `statement` and after `publish`, screenshots in `inventory`, and Molly's own Tarpit checks. In `statement`, the agent reviews its own plan.

## First comparison

[`results/2026-12-25-agent-tool.md`](results/2026-12-25-agent-tool.md) holds 36 runs and 108 calls, made by hand with one model at three effort levels. The `base_commit` in its records was on a branch that `main` did not have yet. The three fixtures are the same here.

- All 36 runs had the right outcome, so these cases do not separate the arms on quality.
- Five handoffs used about five times the total tokens of one agent: about 727,000 against 144,000. An idle agent in that tool already counts about 139,600, so most of the difference is the cost of starting an agent five times.
- Without that fixed cost, the five handoffs used about 28,000 to 31,000 tokens, against about 4,500 for one agent.
- References made the prompts about 70% smaller on the two cases that ran every step, but tokens did not clearly fall. The agents opened everything that was referenced.
- Lower levels for three steps did not clearly save tokens or time.

The tool reported one total for each call, with no split between input, output and cache. An agent with one tool call and an agent with three reported nearly the same total, so the number looks like the size of the final context and not the sum of what was billed.
