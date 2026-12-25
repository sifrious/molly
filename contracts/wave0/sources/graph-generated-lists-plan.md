# Plan: graph-generated lists for the 30 minute sweep

2026-12-21 · Proposal, not built. Checked against Merry `c7bf46f9`.

## The result

Merry’s code graph generates four lists and stores them per commit: seeders, test users on production, screens, and error handling. The half-hour sweep reads those stored lists to decide what to shoot, who to sign in as, and what to do when a cell fails.

Two readings this plan rests on. “The 30 min runs” is the Sweep step, `merry:loop:arrival --step=sweep`, scheduled `everyThirtyMinutes()` in `routes/console.php:35`. “/plan” is this plan document.

## What exists today

- **The sweep.** `app/Loop/Sweep/SweepOperation.php` asks `Sweeps::plan()` for the personas and defaults, measures drift, then picks cells within a budget. A cell is one behavior, one persona and one device. `MERRY_SWEEP_MAX_CELLS` allows 40 cells per sweep, and `MERRY_SWEEP_MAX_AGE_HOURS` reshoots a cell after 24 hours.
- **Shots.** `SweepShots` shoots through `SnapTools` and compares with `ImageDiff`.
- **Named gaps.** `sweep_budget`, `ios_unavailable`, `repository_missing`, `repository_unknown`. A skipped check is a gap, never a pass.
- **The graph.** `merry:codegraph ingest --fetch --queue` runs hourly. Screens are graph nodes.
- **Not checked.** Where `Sweeps::plan()` gets its persona list today, and whether any list of production test accounts already exists. Both need a look before phase 1.

## The four lists

| List | Derived from, with no AI | Stored per row | The sweep uses it to |
| --- | --- | --- | --- |
| Seeders | The seeder classes, read as syntax: the class, the models and factory states it creates, the email literals it writes, and the seed command that runs it | Class, path and line, the personas it creates, the state each persona is left in, the command, a content hash | Know which persona puts a screen in which state, and reseed on a local or test environment when a persona is missing |
| Test users on production | A registry a person keeps, linked by the graph to the seeder persona each account mirrors | A label or email, the tenant, the state the account is meant to be in, its owner, when it was last verified. No passwords and no tokens | Sign in on production as a known account and check its state first |
| Screens | Routes, controllers or Livewire components, views and components | Path, route name, middleware, the state a visitor needs, the mobile variant, the behaviors that cover it | Build the matrix of screens, personas and devices |
| Error handling | The exception handler, `abort()` calls, form request rules, try and catch blocks, outbound HTTP calls and their failure branches, the error views, empty states | Per screen: each failure path, the status or view it ends in, and whether a test covers it | Shoot the error states once a day, and name what failed when a cell breaks |

## Rules for production

1. **Identifiers only.** The registry never holds a credential. Sign-in stays with the worker login Merry already has.
2. **Read only.** A production cell may only load pages. Any route that changes data is left out of the production matrix by its HTTP method and by a list of named exceptions.
3. **Never seed.** Seeders run only on local and test environments. On production a missing or drifted account is the gap `prod_user_unverified` and an ask, not a repair.
4. **A person approves the list.** A production test user joins the matrix only after a person has confirmed it, the same way sweep defaults are approved today.

## Error handling for the sweep itself

| Failure | Named gap | What happens |
| --- | --- | --- |
| Sign-in fails | `persona_login_failed` | One retry, then skip the persona’s cells for this sweep |
| A persona is missing or in the wrong state | `persona_missing` or `persona_drift` | Reseed on local or test; on production, raise an ask |
| The page does not load in time | `cell_timeout` | One retry with a longer wait |
| The route answers 4xx or 5xx | `cell_http_error` | Keep the shot as evidence and file a miss |
| The snap tool is down | `snap_unavailable` | End the sweep early with the cells left counted |
| The same cell fails three sweeps running | `cell_quarantined` | Stop shooting it and raise one Needs-you ask |

Every failure is a gap or a miss with its category. None counts as a pass.

## Storage

- **One snapshot per repository and commit**, with a content hash for each list.
- **Regenerate only on change.** The hourly ingest rebuilds a list only when the files behind it changed: the seeders folder, the routes, the views, the exception handler.
- **The sweep reads the latest verified snapshot.** It does not rebuild anything at sweep time, so the half hour goes to shooting.
- **Changes between snapshots become drift reasons**, such as a new screen, a persona whose state changed, or a new failure path.
- **Three ways to read it:** a command, an MCP read tool, and a page under the project.

## The sweep with the lists

1. The hourly ingest rebuilds any list whose source files changed.
2. On the hour and half hour, the sweep loads the snapshot and builds the matrix.
3. It picks cells by drift and age, within the 40 cell budget.
4. Before shooting, it checks that each persona exists and is in the stored state.
5. It shoots, compares, and files each result or named gap.
6. Once a day, it shoots the error states from the error handling list.

## Phases

| Phase | Delivers | Done when |
| --- | --- | --- |
| 1 | Seeder list | A test seeds a sample app and the list names every persona, its state and its command |
| 2 | Screen list | The stored list matches the screens the graph already shows for one commit |
| 3 | Error handling list | Each screen lists its failure paths, and a screen with none says so |
| 4 | Production test user registry and the read-only guard | A production cell refuses a route that changes data, and an unverified account raises `prod_user_unverified` |
| 5 | The sweep reads the lists, with the failure table above | A sweep run records its snapshot hash, and each failure category appears as its named gap in a test |
| 6 | Command, MCP read and page | The three show the same snapshot |

## Open questions

1. **Is there a list of production test accounts today**, and who owns it?
2. **Which repositories get a production matrix?** Only patient-portal, or others too.
3. **Should error states be shot daily**, or only when the error handling list changes?
4. **Does 40 cells still fit** once error cells and production cells are added, or does each get its own budget?
