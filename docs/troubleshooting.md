# Troubleshooting

Read the saved evidence before trying again. Most problems name themselves in doctor or in the run report:

```bash
php artisan molly:doctor --json
php artisan molly:task TASK --json
php artisan molly:show RUN_ID --verbose
```

## Doctor fails

After any change to `.env` or `config/molly.php`:

```bash
php artisan config:clear
php artisan molly:doctor
```

Restart queue workers after configuration changes too.

Stop queue workers before you update Molly, and start them again after `php artisan migrate`. A worker that keeps running has the earlier code, and that code can let two tasks use one Orb.

| Code | What to do |
| --- | --- |
| `migration_missing` | Run `php artisan migrate`. Without the newest column Molly cannot save the end of a run. A run then fails at its last step, and the next one can fail before it starts, with a database error that names the column, such as `no such column: ended_at`. |
| `database_unavailable` | Fix the application's database connection. |
| `database_unwritable` | Doctor inserted a row inside a transaction, and the database refused it. Free disk space, or make the database file and its directory writable. Doctor rolls the row back. |
| `pest_missing` | Doctor found no `vendor/bin/pest` in the workspace and names the path it checked. Install Pest in the workspace. See [Compatibility](compatibility.md). |
| `git_missing` | Install Git or add it to `PATH`. Without Git, `molly:setup`, `molly:project-init`, `molly:project-new`, `molly:create`, `molly:demo`, `molly:run`, and `molly:review-commit` fail with `GIT_MISSING` before they write anything. `molly:status` reports `git_missing` in its readiness checks and still exits `0`. Doctor's `Git repository` check then has the status `unknown` and the code `git_missing`, because Molly cannot read a repository without Git. |
| `EXTENSION_MISSING` | Enable the PHP extension the message names (`dom`, `pdo`, or `pdo_sqlite`) in the `php.ini` the message names, and confirm with `php -m`. `molly:setup` and `molly:project-init` check Git first and the extensions second, and fail with exit code `1` before they write anything. |
| `NETWORK_UNAVAILABLE` | Composer exited with code `100` because it could not reach a package repository. Check the network connection, DNS, and proxy settings, then run `molly:project-init` again. Molly puts `composer.json` and `composer.lock` back as they were, writes no `.molly/` directory or `config/molly.php`, and does not register the project. A `composer require` you run yourself exits `100` with the same Composer message. |
| `DEPENDENCY_CONFLICT` | Composer exited with code `2` because the application requires or locks a package at a version `sifrious/molly` cannot use, such as `livewire/livewire` `^3.0` when Molly requires `^4.4`. The message names the package, both constraints, and Composer's own explanation. Run the `composer why-not` command from the message, change the constraint that holds the old version, then run `molly:project-init` again. Molly puts `composer.json` and `composer.lock` back as they were, writes no `.molly/` directory or `config/molly.php`, and does not register the project. A `composer require` you run yourself exits `2` with the same Composer explanation. |
| `workspace_not_git` | The workspace is not a Git repository. Molly records the commit each task starts from. `molly:create` does not make that repository. See [Not a Git repository](#not-a-git-repository). |
| `workspace_revision_missing` | The workspace is a Git repository with no commit yet, or the HEAD commit holds none of its files, such as an untracked `backend/` in a committed monorepo. Commit the app in the repository that holds it, then run doctor again. |
| `sandbox_unavailable` | The host cannot isolate the writer and verifier. See [Sandbox unavailable](#sandbox-unavailable). |
| `sandbox_unsafe_override` | Isolation is off by your choice. Keep this to trusted checkouts. |
| `sandbox_container` | The writer and Pest run in a Linux container of the image that `MOLLY_SANDBOX_CONTAINER` names, and a trial container ran. |
| `sandbox_container_not_started` | Docker has the image, and this check started no trial container. The readiness and status pages never start one; run `php artisan molly:doctor` in the workspace. |
| `sandbox_container_unavailable` | Docker does not answer, or did not start the container. See [Sandbox in a container](#sandbox-in-a-container). |
| `sandbox_container_image_missing` | Docker has no image of that name. See [Sandbox in a container](#sandbox-in-a-container). |
| `sandbox_container_unfit` | The image cannot hold a run of this workspace. See [Sandbox in a container](#sandbox-in-a-container). |
| `parallel_process_groups_unavailable` | Install POSIX support, or set `parallel_checks` to `false`. |
| `model_not_configured` | Run `molly:setup --agent=ollama --model=NAME`. |
| `model_not_local` | Choose an installed local model, not a hosted model name. |
| `ollama_unreachable` | Start Ollama (`ollama serve`) or fix `OLLAMA_URL`. When no `ollama` executable is on `PATH`, the message says so and lists the `PATH` doctor searched; install Ollama or add it to `PATH` first. Unreachable is not the same as a missing model. |
| `model_missing` | Ollama is up, but the model is not installed. Run `molly:install-model NAME` for an approved model, pull another model yourself, or fix `MOLLY_LOCAL_MODEL`. |
| `model_exceeds_memory` | The model's size plus `molly.memory.headroom_gb` is more than the available memory `molly:preflight` measures, and Ollama does not hold the model yet. Choose a smaller installed model with `molly:setup`, or free memory. See [Memory](reference/configuration.md#memory). |
| `memory_headroom_invalid` | Set `molly.memory.headroom_gb` to a number of gigabytes, 0 or more. |
| `ollama_config_invalid` | Use a loopback HTTP URL, the Ollama driver, and a positive `molly.timeout`. |
| `settings_invalid` | Molly could not read `settings.json` in `MOLLY_HOME`. The message names the file. Fix its JSON or move the file away, then run doctor again. |
| `provider_not_allowed` | `MOLLY_PROVIDERS` does not name the provider this application uses. Add it to the list or choose another agent, then run `php artisan config:clear`. See [Allowed providers](reference/configuration.md#allowed-providers). |
| `providers_invalid` | `MOLLY_PROVIDERS` has an unknown value or an empty item. The message names it. Molly contacts no provider until you correct the list. |
| `amp_unavailable` | Run `amp usage` and log in to Amp. |
| `clever_disabled` | Use the `local` or `testing` environment, or remove an explicit `false` in `config/molly-complexity.php`. |
| `clever_unavailable` | Check the package install and the application log. Runs still proceed and record Clever as `unavailable`. |
| `jev_capability_missing` | Jev is on, but `laravel/ai` cannot classify. Pin the accepted commit or turn Jev off. See [Jev](reference/configuration.md#jev). |
| `jev_unconfigured` | Jev is on and capable, but `TYPESAFE_API_KEY` is empty or `config/ai.php` predates the TypeSafe provider. |

Informational codes such as `git_repository`, `ollama_endpoint`, `model_fits_memory`, `model_loaded`, `jev_disabled`, and `jev_ready` pass. `model_memory_unknown` has the status `unknown`: Molly could not measure the available memory, the model's size, or the loaded models, so it does not refuse the model, and doctor can still be ready. `molly:preflight` shows which fact is unknown and why.

On a full disk or a read-only path, commands fail with a code, the path they could not write, and the reason the system gave, such as `No space left on device` or `Permission denied`:

| Code | Path |
| --- | --- |
| `ENV_UNWRITABLE` | `.env`, from `molly:setup`. `.env` is left unchanged. |
| `DIRECTORY_UNWRITABLE` | A directory Molly could not create, such as `.molly`. |
| `WORKER_START_FAILED` | `.molly/worker`. |
| `GITIGNORE_UNWRITABLE` | `.gitignore`, from `molly:project-init`. |
| `CONFIG_UNWRITABLE` | `config/molly.php`, from `molly:project-init`. |
| `DEMO_FILE_UNWRITABLE` | `app/Greeting.php` or `tests/Feature/GreetingTest.php`, from `molly:demo`. When `molly:demo` cannot update `.gitignore`, it fails with `GITIGNORE_UNWRITABLE`. |
| `WORKSPACE_IDENTITY_UNWRITABLE` | `.molly/identity.json`. |
| `PROJECT_RECORD_UNWRITABLE` | `.molly/project.json`. |
| `PROJECT_INDEX_UNWRITABLE` | `projects.json` in `MOLLY_HOME`. |
| `DATABASE_UNWRITABLE` | The application database, from `molly:create`. No task is saved. From `molly:project-init`, the migrations did not run and the project is not registered. On a full disk SQLite can report `unable to open database file`; when the disk has less than 1 MiB free, the message adds the bytes free. Free disk space, then run `molly:project-init` again. For `molly:project:index` and `molly:knowledge:index`, the knowledge database, `.molly/knowledge.sqlite` by default. |
| `JOURNAL_WRITE_FAILED` | `.molly/JOURNAL.md`, `.molly/GLOSSARY.md`, a file in `.molly/journal`, a handoff envelope in `.molly/handoffs`, or the ignore rule in `.molly/.gitignore`. A handoff that cannot be saved is not recorded. Without the ignore rule, `molly:create` saves no task. `molly:journal --project --json` keeps its `status: unavailable` document on stdout and prints the coded line on stderr. |
| `LIFECYCLE_UNWRITABLE` | `.molly/lifecycle.jsonl`. The change of the task and its event are saved. The next event writes the missing lines. See [Event history](tasks.md#event-history). For `molly:seam advance`, see [Structured errors](seams.md#structured-errors). |
| `KNOWLEDGE_MANIFEST_UNWRITABLE` | `.molly/graphs/manifest.json`, from `molly:graphs-bootstrap`. A missing `.molly/graphs` directory fails with `DIRECTORY_UNWRITABLE`. |
| `SETTINGS_UNWRITABLE` | `settings.json` in `MOLLY_HOME`, from `molly:settings-set`. The file is left unchanged. |
| `WORKSPACE_WRITE_FAILED` | A selected file, or the directory that holds it, when a run applies the proposal or a retry restores the task's baseline. The path is relative to the workspace. |

Before a run applies the model's proposal, Molly checks that you can write every selected file and the directory that holds it. When one is read-only, the run fails with a message such as `WORKSPACE_WRITE_FAILED: Molly cannot write app/Greeting.php (Permission denied). No files were changed.`, and nothing in the workspace changes. When a write fails partway, for example on a full disk, the message names the file that failed and the reason, and Molly restores the files it had already written. Make the file or directory writable, then run `molly:retry TASK`. A retry makes the same check before it restores the task's baseline. While a selected file or its directory is still read-only, `molly:retry` prints the same message, saves no run, changes no file, and leaves the task `failed`.

## Not a Git repository

Commands that create or run a task refuse a workspace that is not a Git repository: `molly:create`, `molly:demo`, `molly:story`, `molly:start`, `molly:retry`, GitHub issue import, and the web and MCP task tools. They print:

```text
WORKSPACE_NOT_GIT: /path/to/app is not a Git repository. Run git init and commit your work, then try again.
```

Molly refuses before it writes anything, so no task, `.molly` directory, or demo file is created. `molly:start` and `molly:retry` check, in order, the task's state and inputs, including an Orb named with `--orb` (`ORB_NOT_FOUND`), `GIT_MISSING`, `WORKSPACE_NOT_GIT` or `WORKSPACE_REVISION_MISSING`, and then `SANDBOX_UNAVAILABLE` or a `SANDBOX_CONTAINER_` code, all before they take the task lock. The check of a container writes only a directory of its own below `storage/molly` and removes it. When the workspace already has `.molly/lifecycle.jsonl`, the refusal is appended to it as a `start_refused` event; otherwise the command only prints the error. `composer create-project laravel/laravel` and `molly:project-new` do not create a repository. Commit the application yourself, with your own Git identity:

```bash
git init
git add -A
git commit -m "Start"
```

The application does not have to be the repository root. A Laravel app in `backend/` of a repository rooted one level up is accepted, and so is a linked worktree or a submodule, where `.git` is a file. Molly asks Git for the top level with `git rev-parse --show-toplevel`. The workspace stays the app directory: tasks, `.molly/`, and the protected test paths belong to the app, while the revision, branch, and checkout kind come from the repository that contains it. Do not run `git init` inside an app that already sits in a repository. A directory the enclosing repository ignores, such as a scratch copy under an ignored path, is refused with `WORKSPACE_NOT_GIT` and a message naming the repository that ignores it, because its files are in no commit.

A repository with no commit fails with `WORKSPACE_REVISION_MISSING` until the first commit exists, and the same commands write nothing. So does an app whose files are in no commit of the repository that holds it, such as an untracked, not ignored `backend/`: Molly checks `git ls-tree HEAD` under the app and prints the `git -C <repository> add <path>` and `git -C <repository> commit` commands to run. A relative `--workspace` or `PATH`, such as `../orbs/greeting`, resolves once against the directory you run the command in. When Git itself is missing, commands fail with `GIT_MISSING` first. `molly:doctor` and `molly:status` report `workspace_not_git` in the `Git repository` check and never create a repository; `molly:status` still exits `0`.

## .molly is a link

Molly keeps its graph store, manifest, journal, worker record, identity, and receipts in real files under the workspace's `.molly` directory. When `.molly`, or a file or directory inside it, is a symbolic link or resolves outside the workspace, commands fail with `WORKSPACE_PATH_ESCAPE`, name the link and its target, and write nothing. Replace the link with a real directory or file and run the command again.

## Sandbox unavailable

On Linux, Molly runs the writer and the Pest verifier in a Landlock sandbox with private user and network namespaces. Doctor reports it as the Sandbox check. `sandbox_unavailable` means the host lacks those features, which is always true on macOS, and `molly:start` then refuses with `SANDBOX_UNAVAILABLE`.

For a checkout you trust, turn isolation off:

```dotenv
MOLLY_SANDBOX_ALLOW_UNSAFE=true
```

Run `php artisan config:clear` and `php artisan molly:doctor`. Doctor now reports `sandbox_unsafe_override` and passes. The writer and Pest run with your user's permissions from then on, so do not use this for repositories you do not trust or on shared machines. Molly still limits proposals to the allowed files.

On a Mac you can also run the writer and Pest in a Linux container instead; see [Sandbox in a container](#sandbox-in-a-container).

A start refused with `SANDBOX_UNAVAILABLE` saves no run and leaves the task `pending`. Fix the host or the setting, then run `php artisan molly:start TASK` again. Tasks that failed this way in earlier versions are `failed`; use `php artisan molly:retry TASK` for those.

## Sandbox in a container

With `MOLLY_SANDBOX_CONTAINER` set, Molly runs the writer and Pest in a container of that image, with Landlock inside. Before a run is saved, `molly:start` asks Docker and starts one trial container. A problem refuses the start with one of these codes, saves no run, and leaves the task `pending`; doctor reports the same codes in lower case:

| Code | Cause and repair |
| --- | --- |
| `SANDBOX_CONTAINER_UNAVAILABLE` | The `docker` command is missing, Docker does not answer, or it did not start the container. Start Docker (or Colima), or clear `MOLLY_SANDBOX_CONTAINER`. When the message says `bind source path does not exist`, Docker does not share that folder with its virtual machine: Colima shares your home folder and not `/var/folders`, so move the application or the workspace below your home folder. |
| `SANDBOX_CONTAINER_IMAGE_MISSING` | Docker has no image of that name. Molly never pulls or builds one. Build it from the Dockerfile that ships with Molly: `docker build --build-arg PHP=8.4 --tag molly-verifier vendor/sifrious/molly/docker/verifier`. |
| `SANDBOX_CONTAINER_UNFIT` | The image has no FFI, its kernel has no Landlock, or its PHP version is one that `vendor/composer/platform_check.php` of the workspace refuses. The message quotes the first line of what the image said. Build the image again with the PHP version of the application. |

Molly never falls back to a run without isolation when the container fails. To run without it, clear `MOLLY_SANDBOX_CONTAINER` and set `MOLLY_SANDBOX_ALLOW_UNSAFE=true` for a checkout you trust.

When Pest runs longer than its timeout, or a run stops its parallel checks, Molly removes the container by name (`molly-` and 24 hexadecimal characters). A container that nobody waits for ends itself when its time is up.

## Composer cannot find Molly

Molly is not on Packagist yet. Composer needs the repository line:

```bash
composer config repositories.molly vcs https://github.com/sifrious/molly
composer require --dev sifrious/molly:^0.2
```

If the requirement still fails, check the PHP Composer is using and the Laravel version:

```bash
php --version
composer show laravel/framework
composer check-platform-reqs
```

Molly needs PHP 8.3 or later and Laravel 12 or 13. Install a tagged release, not a branch.

`^0.2` does not resolve until `v0.2.0` is tagged; the latest tag is `v0.1.3`. [Release status](getting-started.md#release-status) lists what to install until then.

## An install was interrupted

Run the same command again. `molly:project-init` writes `.molly/project.json` and the `projects.json` entry only after every step succeeds, so an install stopped partway, even with `kill -9`, is never listed as ready. The next run skips what is done and finishes the rest:

- It runs `composer require` again unless `vendor/composer/installed.json` lists `sifrious/molly` and Composer's autoload map includes it. A package directory left behind by a stopped Composer does not count.
- It keeps existing `.molly/` and `/storage/molly/` lines in `.gitignore`, including equivalent ones such as `/.molly` or `/storage/`, an existing `config/molly.php`, and an existing `repositories` entry, and never adds a second one.
- It keeps the project ID from `.molly/identity.json`, so tasks saved before the interruption stay in the project.

Molly writes `project.json`, `projects.json`, and `config/molly.php` to a temporary file in the same directory and renames it into place, so an interrupted write leaves the previous file or no file, never half of one.

`molly:project-new` refuses a directory that an interrupted run left behind with `PROJECT_PATH_NOT_EMPTY`. Run it again with `--force` to delete that directory and create the application again. The demo installer also refuses a non-empty directory; run `bash molly-demo DIR --force` to start over.

If you installed with Composer yourself, run the same `composer require` again, then `php artisan vendor:publish --tag=molly-config` and `php artisan migrate`. Each one skips what is already done. SQLite and MySQL do not run schema changes in a transaction, and Laravel records a migration only after it finishes, so a `migrate` stopped partway, even with `kill -9`, can leave a Molly table, column, or index without its migration recorded. Each Molly migration checks for every table, column, index, and foreign key before it adds one, so the next `migrate` adds only what is missing. On SQLite this includes the copy of `molly_runs` that Laravel makes to add a foreign key: Molly discards the copy, or renames it into place when `molly_runs` was already dropped. Laravel's own migrations in a new application, such as `create_users_table` and `create_jobs_table`, have no such checks, so a kill inside one of them still fails the next `migrate` with `table ... already exists`.

The Bloom plugin install works the same way: run `./bin/molly-bloom-plugin-register` again. Each run deletes the installed `Surfaces.bundle` and copies it again, so a copy stopped partway, even with `kill -9`, is replaced. The script adds `sifrious.molly` to `enabled.json` only after both copies finish, and it writes the new list to a temporary file and renames it into place, so Bloom never reads half a list or enables a plugin whose bundle is incomplete.

## A model install stops

`molly:install-model` names every stop with a code, and nothing it refuses downloads anything. [Install codes](ollama-quickstart.md#install-codes) lists them all. The common ones:

| Code | What to do |
| --- | --- |
| `NO_FIT` | No approved model fits this Mac. `molly:preflight` prints what it measured and what each model needs. |
| `MODEL_FIT_UNKNOWN` | Molly could not measure a fact the decision needs. `molly:preflight` names the unknown fact and why. Fix the probe, then run the install again. |
| `RUNTIME_UNREACHABLE` | Ollama did not answer at the configured URL, so Molly could not read the installed models. Start Ollama with `ollama serve`, or open the Ollama app, then run the install again. |
| `MODEL_MEMORY_INSUFFICIENT` | Preflight reports `memory_unavailable`: a run would refuse every fitting model with the memory available now. Free memory and run `molly:preflight` again. When the message says this Mac's total memory is smaller than the model plus the headroom, only a model Ollama already holds can run. |
| `DOWNLOAD_AUTHORIZATION_REQUIRED` | Check the size, the models directory, and the volume, then run the printed command. It keeps the model and your options, writes `--destination` as a full path, and adds `--approve`. |
| `DOWNLOAD_INTERRUPTED` | Run the same command again. Ollama resumes from the part it kept. |
| `DOWNLOAD_OFFLINE` | Ollama could not reach its registry. Check the network, then run the command again. |
| `DIGEST_MISMATCH` | Ollama rejected a corrupt part, or lists the model with a digest other than the approved one. Run the command again. When the digest still differs, Molly will not use that model; remove it with `ollama rm NAME` if you do not want it. |
| `RUNTIME_VERSION_MISMATCH` | Install Ollama 0.34.4, the version the catalogue pins, then run the command again. |
| `DESTINATION_READ_ONLY`, `DESTINATION_VOLUME_MISSING`, `DESTINATION_REMOVED` | Make the models directory writable, or mount its volume again. Pass `--destination` when the Ollama app keeps models somewhere other than `OLLAMA_MODELS` or `~/.ollama/models`. |
| `DISK_INSUFFICIENT`, `DISK_FULL` | Free space on the models volume. A download must leave 15% of the volume free. |
| `INSTALL_IN_PROGRESS` | Another install is running. Wait for it to finish. |
| `READINESS_FAILED` | The model is installed but failed the readiness check. The `readiness` object in the `--json` result names the step and its code. Run the command again to repeat the check; it does not download anything again. |

Molly never deletes or replaces a model it did not install, and never switches Molly to another model or to a hosted provider when an install stops.

## Pest fails

Read the recorded output, then run the test yourself:

```bash
php artisan molly:show RUN_ID --verbose
vendor/bin/pest tests/Feature/YourTest.php
```

| Reason | Meaning |
| --- | --- |
| `tests_failed` | An assertion failed or a test errored. |
| `no_tests` | Pest found no test in the required file. Check for `<?php` and an `it()` or `test()` call. |
| `no_assertions` | A test ran but asserted nothing. |
| `tests_skipped_or_incomplete` | Skipped or incomplete tests are not passing evidence. |
| `test_timeout` | Pest ran longer than `molly.test_timeout`. |
| `test_process_failed` | The Pest process exited unsuccessfully. |
| `evidence_mismatch` | The JUnit report passed and the process exited 0, but Pest printed a failed test. Read the output with `molly:show RUN_ID --verbose`. A passing test that prints a Pest failure report of its own gets this reason too. |
| `junit_missing` or `junit_invalid` | Molly cannot trust the report. |
| `false_green` | The report passed without naming the required file. |

Do not weaken the assertions to get a retry through.

## The authored test cannot run

After a test-authoring run, `molly:start` and `molly:task` print `Authored test check: bootstrap_error` when some tests cannot run, with each cause and the affected tests. `molly:lock-test --approve` refuses such a test with `AUTHORED_TEST_BROKEN` and locks nothing. With `--json`, the error document adds `authored_test`, the check, and `next`, the command and reason. Run the printed command, usually:

```bash
php artisan molly:retry TASK
```

The retry sends the model the cause and Molly's guidance for it in `previous_attempt.authored_test`. The model may change only the test file, so the guidance puts every fix there:

| Cause | Meaning | Guidance sent to the model |
| --- | --- | --- |
| `database_not_migrated` | A test hit a missing table, and neither the test file nor `tests/Pest.php` applies `RefreshDatabase`. | Add `uses(RefreshDatabase::class);` to the test file. |
| `test_case_not_bound` | Laravel helpers such as `get()` are undefined because the file is not bound to `Tests\TestCase`. | Add `uses(Tests\TestCase::class);` to the test file. |
| `test_helper_not_imported` | The file calls a Pest plugin helper, such as `get()`, `post()`, `actingAs()`, or `livewire()`, without importing it, so PHP reports `Call to undefined function get()`. | The exact import, such as `use function Pest\Laravel\{get, post};`, or the test case form, such as `$this->get(...)`. |
| `test_plugin_missing` | The file calls a Pest plugin helper, but the plugin, such as `pestphp/pest-plugin-laravel`, is not in the workspace's `composer.lock` or `vendor/`. | Call the test case instead, such as `$this->get(...)`, or `Livewire::test()` for components. |
| `test_class_not_imported` | The file names a Laravel testing class, such as `RefreshDatabase`, `WithFaker`, or `Livewire`, without its `use` statement. | The exact `use` statement, such as `use Illuminate\Foundation\Testing\RefreshDatabase;`. |
| `test_support_missing` | A test helper class or Pest function is not loaded, including a class under `Tests\`, `Pest\`, `PHPUnit\`, or Laravel's testing namespaces. | Import it or stop depending on it. |
| `parse_error` | The file does not parse. | Return one complete PHP file. |
| `no_tests` | Pest found no tests in the file. | Declare cases with `it()` or `test()`. |
| `no_assertions` | The tests asserted nothing. | Assert the expected behavior. |
| `tests_skipped` | Pest skipped the tests or marked them incomplete. | Remove `skip()` and `todo()`. |

When a test that already applies `RefreshDatabase` hits a missing table, Molly counts it as missing behavior: the implementation has to add the migration. The same goes for a missing application class or function, such as `App\Livewire\Counter` or `greeting()`: the implementation has to add it. Only the Pest plugin helpers and Laravel testing classes above count as a broken test.

You can also fix the test yourself and run `molly:lock-test TASK --approve` again. The lock runs the test again before it locks anything. When the same cause keeps coming back, the retry stops at `molly.repair.per_failure` with `REPAIR_BUDGET_EXHAUSTED`, and the message tells you to edit the test and lock it.

`pest_run_failed` means Pest did not finish a usable run for a reason outside the test, such as `pest_missing` or `test_timeout`. A rewrite will not fix that, so Molly does not block the lock on it; see [Pest fails](#pest-fails).

## The story has no implementation files

`SCOPE_EMPTY` from `molly:story` means the model named no file Molly may change. The message lists each path it named and why Molly dropped it. Molly lets the implementation change files under `app/`, `routes/`, `resources/`, and `tests/` only, so a story that the model answers with only `config/` or `database/` paths ends here. No task is saved. Run the story again, reword it to name the page or route, or pass the files yourself:

```bash
php artisan molly:story 'STORY' --test=tests/Feature/StoryTest.php --file=routes/web.php
```

## The lock has no implementation files

`SCOPE_REQUIRED` from `molly:lock-test` means the task has no files for the implementation: it has no files derived from a story and you passed no `--file`. The test stays unlocked. The message ends with a command that names existing files from `routes/`, `app/`, and `resources/views/`. Check those files, change them if needed, and run it:

```bash
php artisan molly:lock-test TASK --approve --file=routes/web.php
```

## Tarpit blocks completion

Read the finding: file, line, problem, classification, and recommendation. Only unresolved accidental complexity blocks. `REVIEW_INVALID` means the model returned an incomplete or inconsistent review, so Molly has no review evidence; small models do this often, and a larger one usually fixes it. A passing review never overrides a failed test.

## The model is slow or returns bad changes

The proposal and review requests each get `molly.timeout` seconds (180 by default). A request that runs longer fails with `PROVIDER_TIMEOUT`, described in [The model request fails](#the-model-request-fails). Try a smaller task before raising it.

| Failure | Meaning |
| --- | --- |
| `GENERATION_INVALID` | The model's output did not match the proposal format. |
| `CHANGES_INVALID` | The proposal was empty, repeated a file, or named a file outside the allowed list. |
| `FILE_TOO_LARGE` | A selected file or replacement is over `molly.max_file_bytes`. |
| `NO_CHANGES` | The proposal left the selected files as they were. |
| `TEST_AUTHORING_INVALID` | A written test is not a Pest file Molly can run: missing `<?php`, PHPUnit classes, or routes and schema inside the test. It also covers an `assertSee()`, `assertSeeText()`, `assertDontSee()`, or `assertDontSeeText()` of one character, such as `assertSee('1')`, which proves nothing. The retry sends the message to the model. |

## The model request fails

`molly:story`, `molly:start`, and the Tarpit review send every local model request through one place, so a provider failure reads the same from each of them. The request fails before anything is saved; a run records the message as its error.

| Code | Meaning | What to do |
| --- | --- | --- |
| `MODEL_MEMORY_INSUFFICIENT` | Ollama does not hold the model yet, and its size plus `molly.memory.headroom_gb` is more than the available memory. The message gives all three numbers. Molly refused before sending the request, so Ollama loaded nothing. | Choose a smaller installed model with `php artisan molly:setup`, or free memory and try again. See [Memory](reference/configuration.md#memory). |
| `MEMORY_HEADROOM_INVALID` | `molly.memory.headroom_gb` is not a number of gigabytes, 0 or more. | Fix the value in `config/molly.php`, then run `php artisan config:clear`. |
| `LOCAL_PROVIDER_INVALID` | The Ollama settings are not usable: another driver, a URL that is not loopback HTTP, a missing or cloud model, or a `molly.timeout` that is not a whole number of seconds, 1 or more. For the timeout, the message names the value. | Fix the setting. For the timeout, set `timeout` in `config/molly.php`, then run `php artisan config:clear`. |
| `MODEL_MISSING` | Ollama answered HTTP 404 because it has no model with the configured name. | Run `ollama list`, then choose an installed model with `php artisan molly:setup`. A run never pulls a model; `molly:install-model` installs an approved one after you authorize the download. |
| `PROVIDER_ERROR` | Ollama answered with an HTTP error, such as 500, 503, or 429, or with its own `error` field in place of a chat response. The message gives the HTTP status and the model name, not Ollama's text. | Read the Ollama server log: the terminal running `ollama serve`, or `~/.ollama/logs/server.log` for the macOS app. Fix the cause, then try again. |
| `PROVIDER_RESPONSE_INVALID` | Ollama answered, but the body was not a chat response: truncated JSON, plain text, an empty object, or fields Laravel AI cannot read. Molly uses none of it. | Check that `OLLAMA_URL` points at Ollama itself, then try again. |
| `PROVIDER_TIMEOUT` | Ollama accepted the request but did not answer within `molly.timeout`. The message names the model and the timeout in seconds. | Try a smaller task or a faster model. If you raise `molly.timeout` in `config/molly.php`, run `php artisan config:clear`. |
| `PROVIDER_UNREACHABLE` | Molly could not connect to Ollama at the configured URL, for example because the connection was refused. The message names the URL. | Start Ollama with `ollama serve`, or fix `OLLAMA_URL`. `molly:doctor` reports the same condition as `ollama_unreachable`. |

These messages never include a PHP class name, a file path, or the provider's raw reply. A reply that is a valid chat response but holds the wrong answer shape fails later, with `ACCEPTANCE_INVALID`, `GENERATION_INVALID`, or `REVIEW_INVALID`.

## A parallel check fails

`molly:show RUN_ID --verbose` names the branch. `branch_start_failed`, `branch_timeout`, `branch_cancelled`, `branch_result_invalid`, and `CHECK_PROCESS_GROUP_UNAVAILABLE` all mean one branch did not produce valid evidence. Both branches must; one passing branch cannot stand in for the other. If process groups are the problem, set `parallel_checks` to `false`.

## A task is stuck in running

```bash
php artisan molly:task TASK
php artisan molly:stop TASK
php artisan molly:task TASK
```

`WORKSPACE_BUSY` means another run holds the workspace lock. Check whether it is still working before doing anything else. Do not delete files under `.molly/` to force a retry.

There is one short case. When somebody opens a `molly:run` whose process was killed, Molly holds the same lock for a few milliseconds to [end that run](tasks.md#a-killed-mollyrun). A task that starts at that moment gets `WORKSPACE_BUSY` too. The task is unchanged, and starting it again works. A queue worker does not start it again by itself: run `molly:start`, `molly:retry`, or `molly:queue` again.

When the process that ran the task was killed or its host restarted, run `php artisan molly:retry TASK`. On the same host, the retry sees that no process holds the task's lock, settles the task and its abandoned run with a `RUN_ABANDONED` error, and starts a new attempt. A claim from another host, or from a worker with a fixed `molly.agent_bus.worker_id`, can be recovered this way only after its lease expires. See [Recovery after a crash](tasks.md#recovery-after-a-crash).

## A second worker is refused

`WORKER_CONCURRENCY_UNSUPPORTED` from `molly:worker start` or `restart` means another Molly worker already runs in the workspace, the queue is the database driver on SQLite, and PHP is older than 8.4. Laravel ignores SQLite `transaction_mode` below PHP 8.4, so two workers would fail each other with `database is locked`. Molly started nothing. Stop the other worker with `php artisan molly:worker stop`, adding `--orb=ORB` for an Orb's worker, move to PHP 8.4 or later, or use a MySQL or PostgreSQL queue database. See [Queue requirements](web-interface.md#queue-requirements).

## Retry is rejected

`molly:start` is for pending tasks and `molly:retry` for failed or stopped ones. `ATTEMPT_LIMIT_REACHED` means the task used its attempts (three by default). `REPAIR_BUDGET_EXHAUSTED` means the same failure came back `molly.repair.per_failure` times; for an authored test that cannot run, edit the test and lock it. `COMMAND_ALREADY_SUCCEEDED` means the task already completed. `php artisan molly:advice TASK` says what is allowed.

## The web interface returns 404 or no run appears

Check `.env`:

```dotenv
APP_ENV=local
MOLLY_UI_ENABLED=true
```

Then `php artisan config:clear`. For runs started from the browser, make sure a worker is running and look at `php artisan queue:failed`. Artisan starts need no worker.

## The port is already in use

Only `molly:screens` opens ports, on `127.0.0.1` from 47100 and only while it takes pictures. If another program holds one, `molly:screens` names the port in a `SCREEN_PORT_BUSY` error before it starts a browser and exits with status 1; choose another range with `--port`. The web interface is served by your application: `php artisan serve`, Herd, or your own web server. `molly:worker` runs `queue:work`, and `php artisan mcp:start molly` talks over standard input and output.

`php artisan serve` without `--port` starts at 8000. For each port that is taken it prints `Failed to listen on 127.0.0.1:8000 (reason: Address already in use)`, tries the next one, for up to 10 more ports (`--tries`), and then prints the address it is using, such as `http://127.0.0.1:8001`. Open `/molly` at that address.

With `--port`, or with `SERVER_PORT` set in `.env` or the environment, `serve` uses only that port. When the port is taken, it prints the same `Failed to listen` line and exits with status 1. Choose another port, or find the program that holds it:

```bash
lsof -nP -iTCP:8000 -sTCP:LISTEN
```

## Workspace changed during a run

`WORKSPACE_CHANGED` means a selected file no longer matched what Molly expected. Avoid editing selected files while a run is active. A failed verification does not restore the applied proposal; check `git diff` before retrying.

## Jev did not answer

Advice and plan pages say why. `jev_disabled` is the default. `capability_missing` means `laravel/ai` in your application has no classification API, `invalid_config` means the key is missing, `provider_error` means the request failed, and `low_confidence` means Jev answered below the threshold and Molly kept its own guidance. Doctor reports the first three. See [Jev](reference/configuration.md#jev).

## Output changes in an AI agent session

New Laravel 13 applications require `laravel/pao` for development. When Artisan runs under an AI agent, pao finds the agent through environment variables such as `CLAUDECODE`, `AI_AGENT`, or `CODEX_SANDBOX`, and replaces Laravel's console output style with one that drops colors and box drawing, collapses runs of spaces, removes blank lines, and shortens `...` to `..`.

Molly does not print `--json` documents through that output style. It writes them straight to stdout, so a script, Bloom, or `molly:preflight --snapshot` reads the same bytes in an agent session as in a terminal. The MCP server answers over stdio through `laravel/mcp`, which pao does not change. Tables, notes, and prompts still go through Laravel Prompts, so an agent sees them cleaned.

Molly 0.2.0-RC10 and earlier printed `--json` through the output style, so in every terminal a value lost console style tags such as `<info>`, and in an agent session it also lost runs of spaces. A snapshot those versions saved from `molly:preflight --json` in an agent session lost the spaces in its raw `vm_stat` value, and `molly:preflight --snapshot` refuses it with `SNAPSHOT_INVALID: snapshot_sha256 does not match the facts in the snapshot.` Save the snapshot again with the current version. To see one command's terminal output without pao, set `PAO_DISABLE=1`:

```bash
PAO_DISABLE=1 php artisan molly:preflight
```

## Still stuck

- [Commands](reference/commands.md)
- [Configuration](reference/configuration.md)
- [Verification](verification.md)
