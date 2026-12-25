# Runs recorded before one function decided what comes next

`molly-core` built from commit `6caba5e` wrote these runs of `../m1/task.json` with `../m1/workflow.yaml` against a scripted model. They show that the journal and the evidence bundle of a run did not change, except for times.

| Run | What happened |
| --- | --- |
| `passed` | The first patch passes. |
| `repaired` | The first patch fails verification and the repair passes. |
| `repaired-after-no-code` | The first patch fails, the repair holds no code, and the second repair passes. |
| `no-code` | No reply holds code. The third request would repeat the second one, so it is not sent. |
| `no-progress` | The repair returns the patch that just failed. |
| `out-of-attempts` | All three attempts are used and none passes. |
| `unavailable` | The model does not answer the first request. |
| `unavailable-for-the-repair` | The first patch fails and the model does not answer the repair request. |
| `failed-warm-up` | The model cannot be loaded, so no request is sent. |
| `lost-request` | The process is killed with `kill -9` during its first request. A second process sends the request again and passes. |
| `lost-request-and-failed-warm-up` | The process is killed during its first request. The second process cannot load the model, so it counts the lost request and ends the run. |
| `lost-repair-on-a-new-base` | The first patch is right, but a test needs a file that is missing. The process is killed during the repair request. Then the file is added and the frozen copy of the repository is deleted. The second process freezes it again, counts the lost request, and the first patch passes. |
| `tracked` | The same as `repaired`, with a tracker. |

- `<run>/journal.jsonl`: the journal, exactly as written.
- `<run>/evidence/`: the evidence bundle, exactly as written. Runs that would add nothing new have none.

The commits were made with `GIT_AUTHOR_DATE` and `GIT_COMMITTER_DATE` set to `2026-12-12T12:00:00Z`, so the same files always have the same base revision.

The version that counts every lost request wrote the two runs `lost-request-and-failed-warm-up` and `lost-repair-on-a-new-base`. It also has a new note beside a lost request. In `lost-request`, that note was changed in `accounting.json` and `model-requests.jsonl`, with their two digests in `bundle.sha256`. Everything else in it is as it was written.

In `lost-repair-on-a-new-base`, two lines were taken out of `events.jsonl`, and the numbers after them and the digest in `bundle.sha256` were changed. They said that the second process reused the first verdict. It did not: that verdict was about the old base, and the process verified the patch again.

A verdict has no list of paths at `write_scope` any more (MME-9754), because that list came from the text of the patch. In `repaired`, `no-progress` and `out-of-attempts` it was changed to `null`, in `journal.jsonl` and in each `verdict.json`, with the digests that follow from it. The other runs keep the list, so they show that an older journal is still read.

The isolation text was updated for MME-9798 and MME-9801. Recorded limited verdicts name those controls, and `workspace.acquired` points readers to the command containment in `verdict.json`. The journal chains and bundle manifests include the resulting digests.

Accounting schema 2 (MME-9587) changed how the evidence counts model requests. The journals were not changed, so they show that a journal written with schema 1 is still read. In every run with evidence, `accounting.json`, `model-requests.jsonl` and `bundle.sha256` were written again from the unchanged journal:

- Each request has the fields of schema 2 after the fields of schema 1. The prompt measurements, the cost and the provider's cache and duration counters are `null` with the status `unknown`, because schema 1 did not journal them. `request_category` comes from the stage.
- `accounting.json` has `schema_version`, the warm-ups, the completeness of each total, and a `compatibility` note.
- In `lost-request-and-failed-warm-up`, the only request was interrupted, so no request reported its tokens. Schema 1 wrote 0 for both token totals. Schema 2 writes `null`, in `accounting.json` and in the `run.concluded` event of `events.jsonl`.

Whether Ollama's `prompt_eval_count` includes a cached prefix depends on its version, so each request and warm-up in `accounting.json` and `model-requests.jsonl` got four fields after the others: `provider_version`, `prompt_eval_count_semantics`, `prompt_input_tokens` and `prompt_tokens_uncached`. The `compatibility` note of `accounting.json` got a sentence about them. The journals hold no Ollama version and no cached count, so every recorded request has `null` for three of them and `unknown` for the semantics. Those two files and `bundle.sha256` were written again from the unchanged journals; nothing else changed.

A verdict names its run since the second re-review of wave 2 (`run_id`, which `molly-gate approve` requires to match `--run-id`). Each `evidence/verdict.json` got that line last, with its digest in `bundle.sha256`; the verdicts under `verify/` and the journals are as they were written.

Do not edit the files. Their digests are part of what the tests check.
