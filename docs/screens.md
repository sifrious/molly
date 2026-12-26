# Screens

Molly can photograph every screen of a Laravel application, from known states, and keep an index with a page for each screen. The result is a list of what the application really renders, including the routes nothing reached and the Blade views nothing rendered.

## Take the first pictures

```bash
php artisan molly:screens-install
php artisan molly:screens
```

With the [web interface](web-interface.md) on, open `/molly/screens`.

Without a plan, Molly runs `migrate:fresh` and `db:seed` in a private SQLite file and visits the application signed out. That is enough to see the public pages. To see the rest, describe your states.

## Describe your states

Add `molly-screens.json` to the application root:

```json
{
  "schema": "molly.screen-plan/1",
  "clock": "2026-01-15T15:00:00Z",
  "states": [
    {
      "key": "empty",
      "title": "Nothing set up",
      "description": "Shows every first-run page.",
      "commands": [["migrate:fresh", "--force"], ["db:seed", "--class=EmptySeeder", "--force"]],
      "manifest": ["screens:manifest", "empty"]
    }
  ],
  "exclude": [{"uri": "api/*", "reason": "Returns JSON for machines."}]
}
```

| Key | Meaning |
| --- | --- |
| `clock` | The time the application and the browser both see. |
| `states[].commands` | Artisan commands that build the database, in order. |
| `states[].manifest` | An Artisan command that prints the people and records in the state. Optional. |
| `states[].start` | Paths to begin from. Defaults to `/`. |
| `viewports` | Sizes to photograph. Defaults to 1440 by 1000 and 390 by 844. |
| `exclude` | Route name or URI patterns to skip. Each one needs a reason, and the index shows it. |
| `variants` | Query parameters that choose a different screen on one route, such as `{"projects.show": ["section"]}`. |
| `interactions` | Clicks, fills and key presses that open a dialog or menu worth its own picture. |
| `environment` | Extra environment variables. Molly refuses the ones it sets itself. |
| `max_per_route` | How many URLs to visit for one screen. Defaults to 1. |

The manifest command prints one JSON document:

```json
{
  "schema": "molly.screen-state/1",
  "config_sha256": "…",
  "fingerprint": "…",
  "personas": [{"key": "owner", "name": "Owner", "guard": "web", "user_id": 1, "start": ["/"]}],
  "bindings": {"projects.show": [{"project": 7}]}
}
```

Molly signs each persona in. `bindings` gives it values for routes that need a parameter and that no link reaches.

## Add a useful state, step by step

1. Run `php artisan molly:screens` and filter the index by "Not reached". Each tile says which parameter is missing.
2. Pick one model that several of those routes need. Seed one record of it, with a fixed ID and a fixed date.
3. Add its route to `bindings`, or make sure a visited page links to it.
4. Run `php artisan molly:screens --state=KEY --viewport=desktop --repeat`.
5. Open the new pages. Filter for images that changed when captured again, and give the value that moved a fixed one.
6. Add a separate state when a page looks different because of the data: nothing yet, one record, many records, a failure, a person without access.

## Why two runs match

- Every state starts from a new SQLite file, and Molly restores it before each page.
- `Carbon` and the browser clock are fixed. `Str::random`, `Str::uuid` and `Str::ulid` repeat. While a state is built, Faker and bcrypt salts repeat too.
- Molly takes the picture once the page has stopped changing and no `fetch` or XHR request is still open. It waits up to 3 seconds, and the catalogue says when a page was still changing.
- Motion is off, `Math.random` is seeded, and the browser version is pinned.
- Images are named by their SHA-256, and the catalogue holds no time of its own. Two runs over the same source write the same bytes when the application repeats.

`time()`, `microtime()`, `random_int()` and database `RANDOM()` are not controlled. `--repeat` finds the pages where they show. When only the hidden HTML differs, such as a one-time code in a form, the catalogue leaves out that page's `dom_sha256`. It visits each page twice over one built state, so it cannot see a value that changes when the state is built again. For that, run with `--fresh` twice and compare the `fingerprint` of each state and the catalogue files. File modification times are a common cause. Pictures can differ between operating systems and browser versions, so the catalogue records both.

## What each picture records

The catalogue names the branch, the commit and whether there were uncommitted changes. Each capture lists:

| Key | Meaning |
| --- | --- |
| `files` | The controller, the views, and the project classes loaded after the route matched. Numbers point into the catalogue's own `files` list, which gives each path and its Git blob hash. |
| `tables` | Database tables the page queried after the route matched. |
| `views` | Names of the Blade views it rendered. |

A class that the application loads while it starts, before the route matches, is not listed. Neither are requests the page makes after it loads. On a detached checkout the branch is empty. If you only rename or switch the branch, Molly keeps the pictures and updates the name.

These files are for reading and for import into another application. Molly does not store them in its own tables.

## What the application can touch

On macOS Molly runs the application under `sandbox-exec`. It has no network, cannot read its `.env` files or your home directory, and can write only to `.molly/screens/work`. Molly sets the database, key and storage path itself, and stops before the first command if the application's default database is not the private file. Other hosts have no such sandbox, and Molly refuses unless `MOLLY_SANDBOX_ALLOW_UNSAFE=true`.

The browser loads only from the application. A web font or script from another host does not load, and the screen's page lists it under failed requests. Host fonts yourself to see them in the pictures.

## What it does not do

Molly follows links and the interactions you list. It does not press other buttons or submit forms. A Blade view that no page rendered is listed without a picture. A captured picture shows what rendered; it does not say the screen is right.

## When it runs

`molly:project-init` and `molly:graphs-bootstrap` list the routes and views each time they ingest a project, and photograph them when the plan and the browser are there. The `screens` graph links each screen to its action, views, states and the screens it links to. `php artisan molly:graphs-retry screens:workspace` runs that step again.
