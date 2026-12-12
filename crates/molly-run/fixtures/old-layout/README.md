# Runs written before the journal became the only record

`molly-core` built from commit `ee60267` wrote these two runs of `../m1/task.json` against a scripted model. They show that old run directories still list and replay, and that the evidence bundle kept its file names and shapes.

| Run | What happened |
| --- | --- |
| `old-repaired` | The first patch fails verification and the repair passes. |
| `old-interrupted` | The process is killed with `kill -9` during its model request. A second process takes over, sends the request again and passes. It posts to a tracker. |

- `state/<run>/`: the run directory, without `work/`. The lease token is replaced with zeros.
- `evidence/<run>/`: the evidence bundle, exactly as written.
- `output/<run>.show.json` and `output/<run>.replay.json`: what `molly-core show --json` and a replay of `molly-core run` printed. The state and evidence roots are replaced with `<state>` and `<evidence>`.

Do not edit the files. Their digests are part of what the tests check.
