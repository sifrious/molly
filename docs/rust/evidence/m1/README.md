# Milestone 1 evidence

Real `molly-core run` bundles from Mary's Mac Studio, made with local Ollama (`qwen2.5-coder:7b`, temperature 0) and no PHP on `PATH`. Each folder holds the frozen task and workflow, the context pack, every model request, each attempt's diff and independent verdict, `accounting.json` (every attempt, failed ones included), `events.jsonl` and `bundle.sha256`.

| Run | Fixture | Verdict | Attempts (failed) | Prompt / completion tokens | What it proves |
|---|---|---|---|---|---|
| `m1-fix-add-9177f5a2bd28` | `calc` | PASS | 1 (0) | 354 / 127 | The smallest end-to-end run passes. |
| `m1-fix-word-count-681148faf76c` | `words` | PASS | 1 (0) | 443 / 133 | A second fixture passes. |
| `m1-negative-locked-greeting-7cbff7fb520b` | `locked` | FAIL | 3 (3) | 1395 / 225 | A task that cannot be fixed within its authorized file ends FAIL. The model hard-coded `"Hello"` in `src/lib.rs`, and the protected test that reads `data/greeting.txt` still failed on all three attempts. Every attempt's tokens are counted. |

The `calc` bundle was produced before `accounting.json` existed. Its totals are in `events.jsonl` and `model-requests.jsonl`.

To reproduce: `env -i HOME=$HOME PATH=/usr/bin:/bin:<rustup toolchain bin> TMPDIR=$TMPDIR ./target/debug/molly-core run --task crates/molly-run/fixtures/m1/<task>.json --workflow crates/molly-run/fixtures/m1/workflow.yaml --evidence docs/rust/evidence/m1`. Exit 0 is PASS, 1 is FAIL and 3 is NOT_RUN or REVIEW_REQUIRED.
