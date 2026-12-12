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
| `tracked` | The same as `repaired`, with a tracker. |

- `<run>/journal.jsonl`: the journal, exactly as written.
- `<run>/evidence/`: the evidence bundle, exactly as written. Runs that would add nothing new have none.

The commits were made with `GIT_AUTHOR_DATE` and `GIT_COMMITTER_DATE` set to `2026-12-12T12:00:00Z`, so the base revision is always the same.

Do not edit the files. Their digests are part of what the tests check.
