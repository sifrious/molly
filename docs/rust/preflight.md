# What a run checks before the model is asked

> For maintainers. Applies to `molly-core run` (MME-9774, MME-9523, MME-9359). The code is in `crates/molly-run/src/preflight.rs` and `crates/molly-run/src/preflight/php.rs`.

A verdict should say something about the candidate. When `vendor/` is missing, PHP is too old or the model is not installed, every candidate fails for the same reason, and the model spends tokens on repairs that cannot help. So `molly-core run` first checks whether this machine can run the commands of the task. A check that fails ends the run with `NOT_RUN` and a code of its own, and the model gets no request. Nothing here repairs the machine, and nothing runs code of the repository.

## The checks

The run checks after it froze the base, and before RED, the warm-up or the first request. Each process of a run checks again, as it works out the rest of its plan.

| Check | What it asks | Code when it fails |
| --- | --- | --- |
| `paths` | The run directory, its `work/`, the evidence root and the temp directory each take a new file. The verifier makes its scratch directory in the temp directory. | `path_unwritable` |
| `sandbox` | On macOS, `sandbox-exec` is there. The verifier still tests its profile before any command runs. With `MOLLY_VERIFY_ALLOW_UNISOLATED=1`, and on other systems, the check is skipped and says why. A run never turns the sandbox off. | `sandbox_unavailable` |
| `toolchain` | The program of each command is there and can run: `cargo` and other names on the `PATH`, a program of `vendor/bin/` in the copy of `vendor/`, a script in the frozen base. A program of `vendor/bin/` whose first line names PHP needs `php` on the `PATH`, at least as new as `vendor/composer/platform_check.php` asks. | `toolchain_missing` for `cargo` and `php`, `command_missing` for any other program |
| `vendor` | `vendor/composer/installed.json` names the packages of `composer.lock`, and no package that the tests load stays out of the copy. | `vendor_unavailable`, `composer_lock_missing`, `composer_lock_mismatch`, `linked_package_missing` |
| `vite` | Views that call `@vite` have built assets in the base. | `missing_vite_assets` |
| `database` | The tests use a disposable database on this machine, and they can reach it. | `database_unsafe`, `database_unavailable` |
| `model` | Ollama lists the model of the workflow at `/api/tags`. | `model_unavailable` |

`vendor`, `vite` and `database` apply only when a command runs a program from `vendor/bin/`. A task with `cargo` commands only is never asked about `vendor/`, and these three checks say `skipped` with the reason.

The run checks `model` right before the first warm-up or request of a process, and not earlier. A dispatch that waits at its human boundary sends no request, so a model that is not installed yet does not end it. An endpoint that gives no list at `/api/tags`, such as a scripted model in a test that answers `/api/generate` only, skips the check. The first request then says whether the model is there. The run asks for the list with `GET /api/tags`, which loads no model and costs no token. An endpoint that does not answer fails the check, and the sentence names `--ollama` and not the address, because an address can hold a password.

Each check ends as `passed`, `failed` or `skipped`. A skipped check never counts as passed, and its `reason` says why it did not apply.

## The packages of a PHP project

The verifier works in a checkout of the frozen commit. Only `vendor/` comes from elsewhere, from the copy of the run. So the check `vendor` compares the copy with a lock:

* With a `revision`, `vendor/composer/installed.json` of the folder that `repo` names has to name the packages of `composer.lock` in the commit. The run copies `vendor/` only when it does. [Molly first](../operating/molly-first.md#the-packages-of-a-php-project) has the sentences.
* Without a `revision`, the copy of the folder has to have the packages of its own `composer.lock`. A folder without `composer.lock` gets a warning with the code `composer_lock_missing`, and the run goes on, because nothing says which packages it needs.
* A `vendor/composer/installed.json` that Composer 1 wrote is a JSON list. The run reads the object that Composer 2 writes, and refuses the other one with `vendor_unavailable`.

Composer links a package of a `path` repository into `vendor/`, and every copy of `vendor/` leaves links out. The run refuses such a package with `linked_package_missing` when the tests load it, with and without a `revision`. The tests load a package when one of these holds:

* Its entry in `vendor/composer/installed.json` has an `autoload` section with at least one entry.
* The same entry names a class in `extra.laravel.providers`. Laravel registers that provider on every start of the application.
* A line of `vendor/composer/autoload_files.php` includes a file in its directory, or in the directory that its link leads to.

The rule does not ask whether a test calls the package. The sentence names each package, what loads it, and the command:

```text
linked_package_missing: repo calc: verification runs vendor/bin/pest, and acme/linked (vendor/acme/linked: autoload, Laravel provider). Each of these packages is a link in vendor/ to a Composer path repository, and the tests load it when they start. A copy of vendor/ leaves links out, so the tests would start without it. Install with COMPOSER_MIRROR_PATH_REPOS=1 composer install, so that Composer copies each package into vendor/.
```

A linked package that nothing loads, such as one with assets only, gets a warning with the code `linked_package_left_out`, and the run goes on. The line `repo.warn: left out vendor/...` on stderr names it as before, and `uncertainty` in `verdict.json` has a line that begins with `preflight: linked_package_left_out:`.

A package that `installed.json` names and whose directory is gone, without a link, fails with `vendor_unavailable` when the tests load it.

`molly-core verify` applies the same rule when it copies `vendor/` into its workspace, so a direct verification ends with `NOT_RUN` and `linked_package_missing` before any command runs, and not with `FAIL`.

## Built assets of Vite

The check fails with `missing_vite_assets` when all of these hold:

* The base declares Vite: it has a `vite.config.js`, `.ts`, `.mjs`, `.cjs`, `.mts` or `.cts`, or `package.json` names `vite` in `dependencies` or `devDependencies`.
* A Blade view below `resources/views/` calls `@vite(`.
* The base has no `public/build/manifest.json`, no `public/build/.vite/manifest.json` and no `public/hot`.
* No PHP file below `tests/` calls `withoutVite`.

A test that renders such a view then fails with `ViteManifestNotFoundException`, whatever the candidate does. `public/build/` is in `.gitignore` in most projects, and the checkout of the verifier does not have what Git ignores, also when the folder has it. Call `$this->withoutVite()` in `setUp()` of `tests/TestCase.php`, or commit the built assets. A project without Vite skips the check.

## The database of the tests

The commands get a cleared environment and no `.env`, so the tests take their database settings from `phpunit.xml` (or `phpunit.xml.dist` without it) of the base, then from a committed `.env.testing`, then from `config/database.php`. A value of `phpunit.xml` wins over one of `.env.testing`. The check reads the first two:

| Settings | Result |
| --- | --- |
| No `DB_` setting in either file | `skipped` |
| `DB_HOST`, or the host of `DB_URL`, is not `127.0.0.1`, `::1` or `localhost` | `database_unsafe`. Such a host is shared, perhaps a production one. The sentence names the file and not the host or the password |
| `DB_CONNECTION=sqlite` with `DB_DATABASE=:memory:` | `passed` |
| `DB_CONNECTION=sqlite` with a file that the base has | `passed` |
| `DB_CONNECTION=sqlite` with a file that the base does not have | `database_unavailable` |
| `DB_CONNECTION=sqlite` without `DB_DATABASE` | `skipped`, because `config/database.php` decides |
| `pgsql`, `mysql`, `mariadb` or `sqlsrv` in the sandbox of macOS | `database_unavailable`. The sandbox denies every connection, also to `127.0.0.1` |
| The same without the sandbox | `passed` when the port on this machine answers within two seconds, else `database_unavailable` |

The check cannot tell whether a test touches the database at all. A project whose unit tests never connect, with `DB_CONNECTION=pgsql` in `phpunit.xml`, still fails it on macOS. Set `DB_CONNECTION=sqlite` and `DB_DATABASE=:memory:` in `phpunit.xml` for the tests.

## What a failed check leaves

A failed check ends the run like any run that cannot ask the model:

* `molly-core run` exits 3. Its summary has `"verdict": "NOT_RUN"`, `"model_requests": 0`, and `"preflight"` with the code of each failure once, such as `["linked_package_missing"]`.
* The journal concludes the run, and the result of the conclusion has the same `preflight` list.
* `verdict.json` has a blocker `code: sentence` for each failure, and `preflight` with `failed` and every check with its `status`, `reason`, `note`, `failures` and `warnings`.
* `accounting.json` counts no model request.
* A dispatch with a `workflow` section has no `workflow/receipt.json`, because its implementation never started.

A run that passed its checks has no `preflight` in its summary or verdict. Its warnings are lines of `uncertainty`.

`NOT_RUN` is about the machine, and `FAIL` is about the candidate. The verifier keeps the two apart while the commands run too:

| What happened | Verdict | First blocker |
| --- | --- | --- |
| A check of this page failed | `NOT_RUN` | Its code, such as `vendor_unavailable` |
| The sandbox denied a connection that a test needs | `NOT_RUN` | `infrastructure_unavailable` ([verifier isolation](verifier-isolation.md)) |
| An assertion of a protected test failed | `FAIL` | `command_failed`, with the failing tests |

The model gets a repair request only after `FAIL`.

## Limits

* The checks look at the machine at the moment the run starts. A package that someone removes while the commands run still ends the verification in `NOT_RUN` or `FAIL`.
* `toolchain` asks `php` for its version with `php -r`, and runs nothing of the repository. It does not run `composer`, because no command needs it, and it does not ask which version of `cargo` the base wants.
* The sandbox check looks for `sandbox-exec` only. The self-test of the profile stays in the verifier.
* The verifier binary is not checked. `molly-core run` uses its own binary.
