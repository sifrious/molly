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

`import-run` turns the `accounting.json` of a Molly run into the same records, so a local model's run can be compared too. A run for which the verifier reached no verdict is `NOT_RUN`, not `FAIL`. A run with no model request has no call to record, so `import-run` refuses it. `import-run` leaves warm-ups out, so `tasks` refuses its records. To score a Molly run in a cohort, use `import-task` below.

## Score a cohort

A scorecard answers another question: over a fixed set of tasks, what did each arm finish, and what did all of its work cost? Three schemas hold the answer.

| Schema | Holds |
| --- | --- |
| [`bench-manifest.v1`](schema/bench-manifest.v1.schema.json) | The tasks, arms, pins, hardware and comparisons, fixed before the first run. |
| [`bench-task.v1`](schema/bench-task.v1.schema.json) | One line for each task, arm and repetition, whatever became of it. |
| [`bench-scorecard.v1`](schema/bench-scorecard.v1.schema.json) | The counts for each arm and the matched pairs. |

Try it on the example, in which every number is made up:

```bash
python3 bench/molly_bench.py manifest bench/manifests/synthetic-cohort.json
python3 bench/molly_bench.py scorecard bench/manifests/synthetic-cohort.json bench/manifests/synthetic-cohort.tasks.jsonl
```

`manifest` checks the file and prints its SHA-256 and the order of the runs, in which the arms alternate. It starts nothing.

### Record what became of each task

```bash
# From the evidence of a Molly run
python3 bench/molly_bench.py import-task path/to/evidence/accounting.json --manifest M.json --task T --arm A --repetition 1 --facts facts.json --out tasks.jsonl
# A task that started and left no accounting.json, such as a killed run or one in another harness
python3 bench/molly_bench.py import-task --started-without-evidence "killed after an hour" --ended timed_out --manifest M.json --task T --arm A --repetition 1 --facts facts.json --out tasks.jsonl
# A task that never started
python3 bench/molly_bench.py import-task --not-started "not enough memory" --manifest M.json --task T --arm A --repetition 1 --out tasks.jsonl
# From the records that this benchmark's own runs wrote
python3 bench/molly_bench.py tasks records.jsonl --manifest M.json --facts run-facts.json --out tasks.jsonl
```

A facts file adds what a run does not record about itself, such as `{"cache_state": "cold", "human": {"interventions": 0}}`. It cannot set an outcome or a token count, and it cannot replace a value that the run recorded. An open required check in `verdict.required_checks_unresolved` keeps work that passed from being accepted.

`import-task` reads one run, so its facts file describes that run. `tasks` reads many runs, so its facts file says which run each fact belongs to:

```json
{
  "shared": {"cache_state": "cold"},
  "runs": {"r1": {"human": {"interventions": 1}}, "r2": {"human": {"interventions": 0}}}
}
```

The names under `runs` are the `run_id` values of the records. `shared` applies to every run and takes only `cache_state` and `pins`. A run that is not in the records is refused, and so is a `run_id` that two benches in the records both use. Runs without an entry keep `null`.

`--ended` is `timed_out`, `interrupted`, `abandoned` or `unknown`. Such a task is `NOT_RUN` with `started` true. It holds one interrupted request with no token count, so the totals of its arm become lower bounds.

| Field | Meaning | From a Molly run |
| --- | --- | --- |
| `human.interventions` | How often a person changed, answered, approved or restarted something before the verdict | Not recorded: use a facts file |
| `patch` | Files and lines of the last candidate, and files outside the permitted scope | `candidate.diff` and `task.json` |
| `time_ms.first_useful_result` | From the start to the verifier's first `PASS` or `FAIL` | `events.jsonl` |
| `tool_calls` | Tool calls made by the model | Not recorded: use a facts file |
| `context.omissions` | Items that the context step left out | `pack.json` |

### What is counted

- **An unknown is `null`, never 0.** The scorecard says how many values are unknown.
- **Every started task counts.** `tokens_per_accepted` divides the tokens of all started tasks, failed ones too, by the accepted ones. It is `undefined` when nothing was accepted, a lower bound when a count is missing, and `unknown` when a planned task has no record. `estimated` says that a count in it is an estimate, and the table marks it. Tokens of accepted tasks alone are a separate number.
- **First pass** means accepted with the first reply that did the work. A review request does not count against it, and neither does a lost first request. A `FAIL` verdict or a repair request does, even when the repair was lost.
- **Accepted** needs an independent verdict, no unresolved check, no file outside the scope, and a passed formatting check where the manifest requires one.
- **`NOT_RUN`** means that there is no verdict. `started` says whether the run used anything first.
- **Negative controls and replays** are reported apart and never as accepted work.
- **The total of a Molly request** uses the first of these that its accounting holds: the whole prompt as the provider counted it (`prompt_input_tokens`), the separate counts of Claude, or Molly's own count of the prompt (`logical_input_tokens`), which is an estimate and marks the total as one. Without them, an Ollama total is a lower bound, because Ollama may leave a cached prefix out of its prompt count. That is so for every Ollama run under accounting schema 1.
- **A warm-up is a request** of the kind `other`. Ollama reports no tokens when it only loads the model, so the total of a run with such a warm-up is a lower bound, and the run cannot show a token saving. Accounting schema 1 leaves the warm-up out, so a run that lists no request has an unknown total and not 0.
- **Billed dollars** are 0 for a local model. Otherwise they need the digest of a receipt named `billing`. A price list gives `price_estimate_usd`, which is not a bill.

### When a saving may be claimed

A pair matches when both runs started, used every pin that the manifest names, and had the same known cache state. Otherwise it is `NOT_COMPARABLE` or `NOT_RUN`, with the reason. A comparison must list every field in which its arms differ.

A percentage appears only for matched pairs that both arms completed, only when each of them has a complete count, and only when the candidate was accepted at least as often as the baseline. That last rule looks at every pair in which the baseline started, matched or not:

- A planned run of either arm with no record withholds the saving, because the missing run may be a failed one.
- A candidate that is recorded as never started counts as not accepted.
- A baseline that never started gives the candidate no credit, so its pair is left out.

A second record for the same task, arm and repetition is refused, so nobody can keep the better of two runs. A supported arm that makes runs cannot use a paid provider.

Do not put private task names, prompts or raw results in this folder. Use neutral ids and digests. `import-task` copies no reply, no blocker and no file name.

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

## Resource measurements

`bench/measure.py` measures command duration, CPU time, peak process memory and file size with Python's standard library on macOS or Linux:

```bash
python3 bench/measure.py command --reps 20 --concurrency 1,2,4,8 -- target/debug/molly-core --help
python3 bench/measure.py journals --binary target/debug/molly-core
python3 bench/measure.py stages path/to/journal.jsonl
python3 bench/measure.py footprint target/debug/molly-core
```

Each command prints a `molly-bench-probe.v1` JSON report. `--out` also writes the report to a file. Unknown values remain `null`. Failed commands and timeouts remain in the counts. The report names arms it could not run as `NOT_RUN`, including persistent workers and a cold operating-system page cache.

CPU and memory come from `os.wait4`. Peak memory is the largest single process, rather than the sum of concurrent processes. Linux memory figures may include memory inherited from the Python parent and need a separate check before comparison. Fewer than 20 samples cannot establish a 95th percentile below the maximum. `tests/Bench/test_measure.py` checks report behavior; these tests do not establish performance results.
