# Durable execution evidence (MME-9526)

`m1-fix-add-kill9-20261206183259` is a real `molly-core run` on Mary's Mac Studio:
- Model: local Ollama `qwen2.5-coder:7b`.
- Environment: `env -i`, so no PHP was on the run's `PATH`.
- Setup: the Milestone 1 `calc` task, with `--lease-ttl-ms 2000`.

The first holder (pid 4331) was killed with `kill -9` as soon as it checkpointed `model.requested`, while the model request was in flight.

Transcript (times are EST):

```
first holder pid=4331
kill -9 sent at 18:32:59.616
exit 137                                   # the first holder, killed
--- immediate restart (lease still live):
{"error":"already_leased", "holder":{"pid":4331,"node":"local"}, "expires_at_ms":1796599981448}
exit 4
--- restart after lease expiry:
{"run_id":"m1-fix-add-kill9-20261206183259","verdict":"PASS","attempts":1,"failed_attempts":1,
 "model_requests":2,"prompt_tokens":354,"completion_tokens":127,"wall_ms":1994,"epoch":2,
 "resumed":true,"replayed":false}
exit 0
--- replay:
{... same summary ..., "replayed":true}
exit 0
```

`events.jsonl` is the run's full checkpoint log across both epochs, in this order:
1. Epoch 1: `lease.acquired`, `run.started`, `base.frozen`, `workspace.acquired`, `context.packed`, `deterministic.skipped`, `model.requested`. Then it was killed.
2. Epoch 2: `lease.recovered` (`previous_epoch` 1, previous holder pid 4331), `base.reused`, a fresh `workspace.acquired` (`candidate-e2`), `model.request_interrupted` (epoch 1).
3. Then `model.requested`, `model.receipt`, `patch.applied`, `verification.started`, `verification.verdict` PASS, and `run.concluded`.

`accounting.json` counts the lost request (`interrupted_requests: 1`, tokens unknown) and the answered one (354 prompt and 127 completion tokens).

Not shown here: OS isolation on macOS (MME-7375), and a crash inside finalization.
