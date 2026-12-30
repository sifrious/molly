# Planning

A plan is for a request that is too large for one task. It saves your answers to five questions so the tasks you create afterward start from decisions instead of guesses. A plan does not write code, start a task, or prove anything.

## Start a plan

```bash
php artisan molly:plan 'Let people inspect and retry failed tasks from one page.'
```

Molly asks the questions one at a time and saves each answer before the next:

| Step | The question |
| --- | --- |
| `outcome` | What must the user be able to do, and what is out of scope? |
| `state` | What must be stored, and what can be computed? |
| `laravel` | What does Laravel or the application already provide? |
| `boundaries` | Is a new interface, package, or layer needed? |
| `verification` | Which tests and review evidence will prove it? |

Each question comes with short bundled passages from the Laravel documentation and Mary Perry's Tarpit notes. They are there to prompt you, not to decide for you.

Come back later:

```bash
php artisan molly:plan --resume=PLAN_ID
```

## Skip the questions

If you already made those decisions:

```bash
php artisan molly:plan 'Add a read-only task summary.' --skip-review
```

Skipping records that you chose not to answer. It is not a review.

## From a script

```bash
php artisan molly:plan 'Show pending tasks.' --json --no-interaction
php artisan molly:plan --resume=PLAN_ID --step=outcome \
  --answer='Show pending tasks on one screen. Editing them is out of scope.' \
  --json --no-interaction
```

The JSON includes `next_step`, so a script knows which question is next.

## Turn a plan into tasks

Open the plan in the [web interface](web-interface.md) or use the `molly_task` MCP tool with `operation: from_plan`. Each task still needs one small change, a workspace, allowed files, and a required Pest test. The plan gives the task context; it does not loosen those limits. There is no Artisan command that converts and starts a whole plan at once.

## Ask Jev which question to revisit

Creating, saving, or viewing a plan stays local. Those actions never ask Jev. To request advice explicitly, choose **Ask for a Tarpit suggestion** on the plan page or call the `molly_plan` MCP tool with `operation: suggest` and the saved plan ID.

[Jev is off by default](reference/configuration.md#jev). A request requires `MOLLY_JEV_ENABLED=true`, a provider policy that permits `typesafe`, and Laravel AI's typed classification support with a configured TypeSafe key. The web button only appears when this check passes; a direct web suggestion request otherwise returns `403`. The MCP operation instead returns the recorded result, including `jev_disabled` when the switch is off, without asking the provider.

When a request is allowed, Molly gives Laravel AI the saved description, answers, and guide version, plus IDs and short excerpts from up to five bundled sources selected for that plan. Each excerpt is limited to 3,000 bytes. Molly masks recognized secrets and refuses evidence over 32,768 bytes in its encoded form. The typed Choice question asks for one `focus`: `outcome`, `state`, `laravel`, `boundaries`, or `verification`. It doesn't ask the provider to fill in an answer.

The plan stores the result's status and reason, focus, confidence and choice probabilities when available, provider and any reported model, evaluation time, and the answers used. An evaluated result also records the suggested question and its source references. If you edit an answer, the previous suggestion becomes stale. Advice does not answer a question for you, determine the next required step. It does not start any tasks. When Jev cannot make a usable suggestion, your saved answers and the normal review steps still apply.

## Next

- [Tasks](tasks.md)
- [Web interface](web-interface.md)
- [Laravel knowledge](knowledge-graph.md)
